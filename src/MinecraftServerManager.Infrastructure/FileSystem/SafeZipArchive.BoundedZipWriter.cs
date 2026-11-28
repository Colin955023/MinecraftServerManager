using System.Buffers;
using System.Collections.Frozen;
using System.IO.Compression;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.FileSystem;

public static partial class SafeZipArchive
{
    public sealed class BoundedZipWriter : IDisposable
    {
        private static readonly FrozenSet<string> AlreadyCompressedExtensions = FrozenSet.Create(
            StringComparer.OrdinalIgnoreCase,
            ".jar", ".zip", ".gz", ".tgz",
            ".png", ".jpg", ".jpeg", ".webp", ".ogg", ".mp3",
            ".xz", ".7z", ".zst", ".bz2", ".rar");

        private readonly string _targetPath;
        private readonly string _temporaryPath;
        private readonly FileStream _stream;
        private readonly ZipArchive _archive;
        private readonly int _maxMembers;
        private readonly long _maxTotalBytes;
        private readonly long _maxMemberBytes;
        private readonly PathCollisionTracker _collisions = new();
        private long _totalBytes;
        private bool _archiveClosed;
        private bool _completed;
        private bool _disposed;

        internal BoundedZipWriter(string targetPath, int maxMembers, long maxTotalBytes, long maxMemberBytes)
        {
            ArgumentOutOfRangeException.ThrowIfNegative(maxMembers);
            _targetPath = SafeFileSystem.ResolveStablePath(targetPath, createParent: true);
            _temporaryPath = AtomicFileWriter.CreateTempSiblingPath(_targetPath);
            _maxMembers = maxMembers;
            _maxTotalBytes = maxTotalBytes;
            _maxMemberBytes = maxMemberBytes;
            FileStream? stream = null;
            try
            {
                stream = new FileStream(
                    _temporaryPath,
                    FileMode.CreateNew,
                    FileAccess.ReadWrite,
                    FileShare.None,
                    1024 * 1024,
                    FileOptions.None);
                _archive = new ZipArchive(stream, ZipArchiveMode.Create, leaveOpen: true);
                _stream = stream;
            }
            catch (Exception)
            {
                // 建構失敗不會呼叫 Dispose：自行釋放串流並清除暫存檔
                stream?.Dispose();
                SafeFileSystem.TryDeleteFile(_temporaryPath);
                throw;
            }
        }

        public void SetComment(string comment)
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            _archive.Comment = comment;
        }

        public long WriteFile(string memberName, string sourcePath)
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            ThrowIfCompleted();
            // 單次開啟：以同一串流取得長度並讀取，避免檢查後檔案被替換
            // 外層已使用 80 KB 緩衝，停用 FileStream 內部緩衝避免重複複製
            using var input = SafeFileSystem.OpenRead(sourcePath, FileShare.Read, bufferSize: 0);
            return WriteMember(memberName, input, live: false)!.Value;
        }

        /// <summary>於已驗證的根目錄下寫入來源檔（免去每個檔案重複驗證上層目錄）</summary>
        public long WriteFileUnder(string validatedRoot, string relativePath)
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            ThrowIfCompleted();
            using var input = SafeFileSystem.OpenReadUnder(validatedRoot, relativePath, FileShare.Read, bufferSize: 0);
            return WriteMember(relativePath, input, live: false)!.Value;
        }

        /// <summary>執行中伺服器的來源檔：允許同時寫入、只複製開檔當下的長度；被其他行程鎖定時略過並回傳 null</summary>
        public long? TryWriteLiveFile(string memberName, string sourcePath)
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            ThrowIfCompleted();
            using var input = TryOpenShared(sourcePath);
            return input is null ? null : WriteMember(memberName, input, live: true);
        }

        /// <summary>於已驗證的根目錄下寫入執行中伺服器來源檔；被其他行程鎖定時略過並回傳 null</summary>
        public long? TryWriteLiveFileUnder(string validatedRoot, string relativePath)
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            ThrowIfCompleted();
            using var input = TryOpenSharedUnder(validatedRoot, relativePath);
            return input is null ? null : WriteMember(relativePath, input, live: true);
        }

        private static FileStream? TryOpenShared(string sourcePath)
        {
            try
            {
                return SafeFileSystem.OpenRead(sourcePath, FileShare.ReadWrite | FileShare.Delete, bufferSize: 0);
            }
            catch (IOException ex) when (IsLockConflict(ex))
            {
                return null;
            }
        }

        private static FileStream? TryOpenSharedUnder(string validatedRoot, string relativePath)
        {
            try
            {
                return SafeFileSystem.OpenReadUnder(validatedRoot, relativePath, FileShare.ReadWrite | FileShare.Delete, bufferSize: 0);
            }
            catch (IOException ex) when (IsLockConflict(ex))
            {
                return null;
            }
        }

        /// <summary>共用衝突或位元組範圍鎖定（ERROR_SHARING_VIOLATION／ERROR_LOCK_VIOLATION）</summary>
        private static bool IsLockConflict(IOException ex) => (ex.HResult & 0xFFFF) is 32 or 33;

        private long? WriteMember(string memberName, FileStream input, bool live)
        {
            string source = input.Name;
            long fileLength = input.Length;
            byte[] buffer = ArrayPool<byte>.Shared.Rent(81920);
            try
            {
                // 執行中模式先讀第一段再建立成員：成員一旦建立就無法移除，被鎖定的檔案須在此之前略過
                int pending = 0;
                if (live && fileLength > 0)
                {
                    try
                    {
                        pending = input.Read(buffer, 0, (int)Math.Min(buffer.Length, fileLength));
                    }
                    catch (IOException ex) when (IsLockConflict(ex))
                    {
                        return null;
                    }

                    if (pending == 0)
                    {
                        throw new SafeArchiveException($"壓縮來源檔案在讀取期間縮短： {source}");
                    }
                }

                string normalized = PrepareMember(memberName, fileLength);
                ReadOnlySpan<char> extension = Path.GetExtension(normalized.AsSpan());
                CompressionLevel compressionLevel = !extension.IsEmpty &&
                    AlreadyCompressedExtensions.GetAlternateLookup<ReadOnlySpan<char>>().Contains(extension)
                    ? CompressionLevel.NoCompression
                    : CompressionLevel.Fastest;
                // ZIP 規範要求成員名稱以 '/' 分隔，其他解壓工具才能正確還原目錄結構
                var entry = _archive.CreateEntry(normalized.Replace(Path.DirectorySeparatorChar, '/'), compressionLevel);
                using var output = entry.Open();
                output.Write(buffer, 0, pending);
                long copied = pending;
                while (copied < fileLength)
                {
                    long remaining = fileLength - copied;
                    // 離線模式多讀一個位元組以偵測成長；執行中模式只複製到開檔時的長度
                    int requested = (int)Math.Min(buffer.Length, live ? remaining : remaining + 1);
                    int read = input.Read(buffer, 0, requested);
                    if (read == 0)
                    {
                        break;
                    }

                    copied += read;
                    if (copied > fileLength)
                    {
                        throw new SafeArchiveException($"壓縮來源檔案在讀取期間成長： {source}");
                    }

                    output.Write(buffer, 0, read);
                }

                if (copied != fileLength)
                {
                    throw new SafeArchiveException($"壓縮來源檔案在讀取期間縮短： {source}");
                }

                // 確認已達 EOF（涵蓋 0 位元組檔案於讀取期間成長）
                if (!live && input.ReadByte() != -1)
                {
                    throw new SafeArchiveException($"壓縮來源檔案在讀取期間成長： {source}");
                }

                return copied;
            }
            finally
            {
                ArrayPool<byte>.Shared.Return(buffer);
            }
        }

        public void Complete()
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            ThrowIfCompleted();
            if (_archiveClosed)
            {
                throw new InvalidOperationException("ZIP 寫入器已關閉，無法再次完成");
            }

            CloseArchive(flushToDisk: true);
            VerifyMemberCount();
            if (!AtomicFileWriter.ReplaceFile(_temporaryPath, _targetPath))
            {
                throw new SafeArchiveException($"無法完成 ZIP 原子替換： {_targetPath}");
            }

            _completed = true;
        }

        public void Dispose()
        {
            if (_disposed)
            {
                return;
            }

            _disposed = true;
            if (!_completed)
            {
                CloseArchive(flushToDisk: false);
                SafeFileSystem.TryDeleteFile(_temporaryPath);
            }
        }

        /// <summary>替換前重新開啟暫存檔核對成員數，確保中央目錄完整</summary>
        private void VerifyMemberCount()
        {
            int actual;
            using (var verify = new ZipArchive(
                new FileStream(_temporaryPath, FileMode.Open, FileAccess.Read, FileShare.Read, 4096, FileOptions.None),
                ZipArchiveMode.Read,
                leaveOpen: false))
            {
                actual = verify.Entries.Count;
            }

            if (actual != _collisions.Count)
            {
                throw new SafeArchiveException($"ZIP 成員數驗證失敗（預期 {_collisions.Count}，實際 {actual}）： {_targetPath}");
            }
        }

        private void ThrowIfCompleted()
        {
            if (_completed)
            {
                throw new InvalidOperationException("ZIP 寫入器已完成");
            }
        }

        /// <summary>只關閉一次封存與串流，避免重複處置</summary>
        private void CloseArchive(bool flushToDisk)
        {
            if (_archiveClosed)
            {
                return;
            }

            _archiveClosed = true;
            try
            {
                _archive.Dispose();
                if (flushToDisk)
                {
                    _stream.Flush(true);
                }
            }
            finally
            {
                _stream.Dispose();
            }
        }

        private string PrepareMember(string memberName, long size)
        {
            if (size < 0 || size > _maxMemberBytes)
            {
                throw new SafeArchiveException($"壓縮檔成員過大： {memberName}");
            }

            if (_collisions.Count >= _maxMembers || _totalBytes > _maxTotalBytes - size)
            {
                throw new SafeArchiveException("壓縮檔輸出超過安全上限");
            }

            string normalized = SanitizeMemberName(memberName);
            _collisions.Add(normalized, isDirectory: false, memberName);
            _totalBytes += size;
            return normalized;
        }
    }

    private sealed record PreparedMember(ZipArchiveEntry Entry, string RelativePath);
}
