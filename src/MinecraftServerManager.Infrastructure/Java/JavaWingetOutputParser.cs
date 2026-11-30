using System.Buffers;
using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Domain.ValueObjects;

namespace MinecraftServerManager.Infrastructure.Java;

/// <summary>winget list 單筆解析結果；以 <c>--source</c> 限定來源時 winget 不輸出來源欄，<see cref="Source"/> 為 null</summary>
internal sealed record JavaWingetListEntry(
    string PackageId,
    string InstalledVersion,
    string? AvailableVersion,
    string? Source)
{
    public bool HasUpdate => !string.IsNullOrWhiteSpace(AvailableVersion);
}

/// <summary>跨語系解析 <c>winget list --id {id} --exact --source winget</c> 輸出</summary>
internal static class JavaWingetOutputParser
{
    private const int MinSeparatorLength = 5;
    private const char EllipsisChar = '\u2026';
    private static readonly SearchValues<char> SpinnerChars = SearchValues.Create("-\\|/");
    private static readonly SearchValues<char> ProgressBlockChars = SearchValues.Create("█▓▒░▄▀■□▪▫");
    private static readonly char[] LineSeparators = ['\r', '\n'];
    private static readonly char[] WhitespaceSeparators = [' ', '\t'];

    /// <summary>從 winget list 標準輸出解析單筆套件狀態；找不到有效資料列時回傳 null</summary>
    public static JavaWingetListEntry? ParseListOutput(string? output, string? expectedPackageId = null)
    {
        if (string.IsNullOrWhiteSpace(output))
        {
            return null;
        }

        string[] rawLines = output.Split(LineSeparators, StringSplitOptions.RemoveEmptyEntries);
        var cleanLines = new List<string>(rawLines.Length);
        foreach (string rawLine in rawLines)
        {
            string normalized = rawLine.AsSpan().Contains('\x1B')
                ? ModHelpers.StripColorAndFormattingCodes(rawLine)
                : rawLine;
            string trimmed = normalized.Trim();
            if (trimmed.Length == 0)
            {
                continue;
            }

            if (!IsSeparatorLine(trimmed) && IsProgressNoiseLine(trimmed))
            {
                continue;
            }

            cleanLines.Add(normalized.TrimEnd());
        }

        int separatorIndex = FindSeparatorIndex(cleanLines);
        if (separatorIndex < 0)
        {
            return null;
        }

        int headerColumnCount = separatorIndex > 0
            ? CountColumnsByDoubleSpace(cleanLines[separatorIndex - 1])
            : 0;

        for (int i = separatorIndex + 1; i < cleanLines.Count; i++)
        {
            string dataLine = cleanLines[i].Trim();
            if (dataLine.Length == 0 || IsSeparatorLine(dataLine))
            {
                continue;
            }

            if (TryParseDataRow(dataLine, headerColumnCount, expectedPackageId, out var entry))
            {
                return entry;
            }
        }

        return null;
    }

    internal static bool IsSeparatorLine(ReadOnlySpan<char> trimmedLine)
    {
        if (trimmedLine.Length < MinSeparatorLength)
        {
            return false;
        }

        return !trimmedLine.ContainsAnyExcept('-');
    }

    private static bool IsProgressNoiseLine(ReadOnlySpan<char> trimmedLine)
    {
        // winget 旋轉進度符號通常是單字元（- \ | /）或僅含方塊進度條與百分比
        if (trimmedLine.Length <= 2 && !trimmedLine.ContainsAnyExcept(SpinnerChars))
        {
            return true;
        }

        return trimmedLine.ContainsAny(ProgressBlockChars);
    }

    private static int FindSeparatorIndex(List<string> lines)
    {
        for (int i = 0; i < lines.Count; i++)
        {
            if (IsSeparatorLine(lines[i].AsSpan().Trim()))
            {
                return i;
            }
        }

        return -1;
    }

    /// <summary>以連續兩個以上空白計算表頭欄數（不相依於特定語系標題文字）</summary>
    private static int CountColumnsByDoubleSpace(string headerLine)
    {
        ReadOnlySpan<char> span = headerLine.AsSpan().Trim();
        if (span.IsEmpty)
        {
            return 0;
        }

        int columns = 1;
        int spaceRun = 0;
        foreach (char ch in span)
        {
            if (ch is ' ' or '\t')
            {
                spaceRun++;
            }
            else
            {
                if (spaceRun >= 2)
                {
                    columns++;
                }

                spaceRun = 0;
            }
        }

        return columns;
    }

    private static bool TryParseDataRow(
        string dataLine,
        int headerColumnCount,
        string? expectedPackageId,
        out JavaWingetListEntry? entry)
    {
        entry = null;

        // 優先以已知的預期 PackageId 定位，不受前面 Name 欄位空白或 CJK 全形寬度影響
        if (!string.IsNullOrWhiteSpace(expectedPackageId) &&
            TryLocateExpectedPackageIdEnd(dataLine, expectedPackageId, out string matchedId, out int afterIdIndex))
        {
            string[] tailTokens = dataLine[afterIdIndex..].Split(WhitespaceSeparators, StringSplitOptions.RemoveEmptyEntries);
            return TryBuildEntryFromTail(matchedId, tailTokens, out entry);
        }

        // 未提供 expectedPackageId（或該 ID 被嚴重截斷）時，從右端依內容辨識：
        // 末欄無數字者為來源（--source 指定時 winget 不輸出此欄），其前為版本欄（依表頭判斷是否含「可用」），再前一欄為 ID
        string[] tokens = dataLine.Split(WhitespaceSeparators, StringSplitOptions.RemoveEmptyEntries);
        if (tokens.Length < 3)
        {
            return false;
        }

        bool hasSource = !IsVersionLike(tokens[^1]);
        int versionColumns = headerColumnCount - 2 - (hasSource ? 1 : 0);
        if (versionColumns is < 1 or > 2)
        {
            versionColumns = 1;
        }

        int idIndex = tokens.Length - (hasSource ? 1 : 0) - versionColumns - 1;
        if (idIndex < 1)
        {
            return false;
        }

        return TryBuildEntryFromTail(tokens[idIndex], tokens[(idIndex + 1)..], out entry);
    }

    /// <summary>解析 ID 之後的欄位：首欄為已安裝版本，其餘含數字者為可用版本，末欄無數字者為來源</summary>
    private static bool TryBuildEntryFromTail(
        string packageId,
        string[] tailTokens,
        out JavaWingetListEntry? entry)
    {
        entry = null;
        if (tailTokens.Length == 0)
        {
            return false;
        }

        // winget 對無法精確判定的版本會輸出「< 1.2.3」或「> 1.2.3」，兩個符記合併為單一版本欄
        int index = 0;
        string installedVersion = tailTokens[index++];
        if (installedVersion is "<" or ">" && index < tailTokens.Length)
        {
            installedVersion = $"{installedVersion} {tailTokens[index++]}";
        }

        string? source = null;
        int lastIndex = tailTokens.Length;
        if (lastIndex > index && !IsVersionLike(tailTokens[^1]))
        {
            source = tailTokens[^1];
            lastIndex--;
        }

        string? availableCandidate = lastIndex > index ? tailTokens[index] : null;
        return TryCreateEntry(packageId, installedVersion, availableCandidate, source, out entry);
    }

    private static bool IsVersionLike(ReadOnlySpan<char> token) => token.ContainsAnyInRange('0', '9');

    private static bool TryLocateExpectedPackageIdEnd(
        string dataLine,
        string expectedPackageId,
        out string matchedId,
        out int afterIdIndex)
    {
        matchedId = expectedPackageId;
        afterIdIndex = -1;

        int searchStart = 0;
        while (searchStart < dataLine.Length)
        {
            int idx = dataLine.IndexOf(expectedPackageId, searchStart, StringComparison.OrdinalIgnoreCase);
            if (idx < 0)
            {
                break;
            }

            int end = idx + expectedPackageId.Length;
            bool leftBoundary = idx == 0 || char.IsWhiteSpace(dataLine[idx - 1]);
            bool rightBoundary = end == dataLine.Length || char.IsWhiteSpace(dataLine[end]);
            if (leftBoundary && rightBoundary)
            {
                matchedId = dataLine[idx..end];
                afterIdIndex = end;
                return true;
            }

            searchStart = idx + 1;
        }

        // 欄寬過窄時 winget 可能在 ID 尾端加上 '…' 截斷
        int pos = 0;
        while (pos < dataLine.Length)
        {
            while (pos < dataLine.Length && char.IsWhiteSpace(dataLine[pos]))
            {
                pos++;
            }

            int start = pos;
            while (pos < dataLine.Length && !char.IsWhiteSpace(dataLine[pos]))
            {
                pos++;
            }

            if (pos > start)
            {
                ReadOnlySpan<char> token = dataLine.AsSpan(start, pos - start);
                if (token.Length >= 6 &&
                    token[^1] == EllipsisChar &&
                    expectedPackageId.AsSpan().StartsWith(token[..^1], StringComparison.OrdinalIgnoreCase))
                {
                    matchedId = expectedPackageId;
                    afterIdIndex = pos;
                    return true;
                }
            }
        }

        return false;
    }

    private static bool TryCreateEntry(
        string packageId,
        string installedVersion,
        string? availableCandidate,
        string? source,
        out JavaWingetListEntry? entry)
    {
        entry = null;
        if (string.IsNullOrWhiteSpace(packageId) ||
            string.IsNullOrWhiteSpace(installedVersion) ||
            !IsVersionLike(installedVersion))
        {
            return false;
        }

        string? resolvedAvailable = NormalizeAvailableVersion(installedVersion, availableCandidate);
        entry = new JavaWingetListEntry(packageId, installedVersion, resolvedAvailable, source);
        return true;
    }

    private static string? NormalizeAvailableVersion(string installedVersion, string? availableCandidate)
    {
        if (string.IsNullOrWhiteSpace(availableCandidate))
        {
            return null;
        }

        string trimmed = availableCandidate.Trim();
        if (trimmed is "-" or "N/A" or "n/a" ||
            !trimmed.AsSpan().ContainsAnyInRange('0', '9') ||
            string.Equals(trimmed, installedVersion, StringComparison.OrdinalIgnoreCase))
        {
            return null;
        }

        // 若版號未遭 '…' 截斷，以分段數值比較確認可用版本確實高於已安裝版本
        if (!trimmed.Contains(EllipsisChar, StringComparison.Ordinal) &&
            !installedVersion.Contains(EllipsisChar, StringComparison.Ordinal) &&
            CompareVersions(trimmed, installedVersion) <= 0)
        {
            return null;
        }

        return trimmed;
    }

    internal static int CompareVersions(string left, string right)
    {
        ReadOnlySpan<char> leftSpan = left.AsSpan();
        ReadOnlySpan<char> rightSpan = right.AsSpan();

        int i = 0;
        int j = 0;
        while (i < leftSpan.Length || j < rightSpan.Length)
        {
            while (i < leftSpan.Length && !char.IsAsciiLetterOrDigit(leftSpan[i]))
            {
                i++;
            }

            while (j < rightSpan.Length && !char.IsAsciiLetterOrDigit(rightSpan[j]))
            {
                j++;
            }

            if (i >= leftSpan.Length || j >= rightSpan.Length)
            {
                return (i < leftSpan.Length).CompareTo(j < rightSpan.Length);
            }

            int leftStart = i;
            bool leftIsDigit = char.IsAsciiDigit(leftSpan[i]);
            while (i < leftSpan.Length && char.IsAsciiDigit(leftSpan[i]) == leftIsDigit && char.IsAsciiLetterOrDigit(leftSpan[i]))
            {
                i++;
            }

            int rightStart = j;
            bool rightIsDigit = char.IsAsciiDigit(rightSpan[j]);
            while (j < rightSpan.Length && char.IsAsciiDigit(rightSpan[j]) == rightIsDigit && char.IsAsciiLetterOrDigit(rightSpan[j]))
            {
                j++;
            }

            ReadOnlySpan<char> leftSeg = leftSpan[leftStart..i];
            ReadOnlySpan<char> rightSeg = rightSpan[rightStart..j];

            int cmp;
            if (leftIsDigit && rightIsDigit)
            {
                ReadOnlySpan<char> lTrim = leftSeg.TrimStart('0');
                ReadOnlySpan<char> rTrim = rightSeg.TrimStart('0');
                cmp = NumericSegmentComparer.Compare(
                    lTrim.IsEmpty ? "0" : lTrim,
                    rTrim.IsEmpty ? "0" : rTrim);
            }
            else if (leftIsDigit != rightIsDigit)
            {
                cmp = leftIsDigit ? 1 : -1;
            }
            else
            {
                cmp = leftSeg.CompareTo(rightSeg, StringComparison.OrdinalIgnoreCase);
            }

            if (cmp != 0)
            {
                return cmp;
            }
        }

        return 0;
    }
}
