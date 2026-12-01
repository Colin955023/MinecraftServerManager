namespace MinecraftServerManager.Domain.ValueObjects;

/// <summary>純 ASCII 數字段的數值比較（不溢位）；呼叫端須先去除前導零</summary>
public static class NumericSegmentComparer
{
    /// <summary>先比長度再逐字比較；長度不同即可判定大小，避免轉換為整數溢位</summary>
    public static int Compare(ReadOnlySpan<char> left, ReadOnlySpan<char> right)
    {
        return left.Length != right.Length
            ? left.Length.CompareTo(right.Length)
            : left.SequenceCompareTo(right);
    }

    /// <summary>去除前導零（全零視為 "0"）後進行無溢位數值比較</summary>
    public static int CompareTrimmingLeadingZeros(ReadOnlySpan<char> left, ReadOnlySpan<char> right) =>
        Compare(TrimLeadingZeros(left), TrimLeadingZeros(right));

    /// <summary>去除數字段前導零（全零視為 "0"）</summary>
    public static ReadOnlySpan<char> TrimLeadingZeros(ReadOnlySpan<char> span)
    {
        ReadOnlySpan<char> trimmed = span.TrimStart('0');
        return trimmed.IsEmpty ? "0" : trimmed;
    }
}
