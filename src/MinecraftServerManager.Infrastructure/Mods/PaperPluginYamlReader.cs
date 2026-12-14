using System.Text;
using MinecraftServerManager.Core.Utilities;

namespace MinecraftServerManager.Infrastructure.Mods;

/// <summary>Paper 外掛 plugin.yml / paper-plugin.yml 輕量無相依解析器</summary>
internal static class PaperPluginYamlReader
{
    public readonly record struct PluginMetadata(
        string? Name,
        string? Version,
        string? Description,
        string? Authors,
        string? MinecraftVersion);

    public static PluginMetadata Parse(string content)
    {
        if (string.IsNullOrWhiteSpace(content))
        {
            return default;
        }

        string? name = null;
        string? version = null;
        string? description = null;
        string? apiVersion = null;
        var authors = new List<string>();
        var seenAuthors = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        bool inAuthorsList = false;
        bool inBlockDescription = false;
        StringBuilder? blockDesc = null;

        ReadOnlySpan<char> span = content.AsSpan().TrimStart('\uFEFF');
        foreach (ReadOnlySpan<char> rawLine in span.EnumerateLines())
        {
            int indent = 0;
            while (indent < rawLine.Length && rawLine[indent] is ' ' or '\t')
            {
                indent++;
            }

            ReadOnlySpan<char> trimmed = rawLine[indent..].TrimEnd();
            if (trimmed.IsEmpty || trimmed[0] == '#')
            {
                continue;
            }

            if (inBlockDescription)
            {
                if (indent > 0)
                {
                    blockDesc ??= new StringBuilder();
                    if (blockDesc.Length > 0)
                    {
                        blockDesc.Append(' ');
                    }

                    blockDesc.Append(trimmed);
                    continue;
                }

                if (blockDesc is { Length: > 0 })
                {
                    description ??= blockDesc.ToString();
                }

                inBlockDescription = false;
            }

            if (inAuthorsList)
            {
                if (trimmed[0] == '-' && (trimmed.Length == 1 || char.IsWhiteSpace(trimmed[1])))
                {
                    ReadOnlySpan<char> itemSpan = trimmed.Length > 1 ? trimmed[1..].Trim() : ReadOnlySpan<char>.Empty;
                    AddAuthorIfValid(ParseScalar(itemSpan), authors, seenAuthors);
                    continue;
                }

                inAuthorsList = false;
                if (indent > 0)
                {
                    continue;
                }
            }

            if (indent > 0)
            {
                continue;
            }

            int colon = trimmed.IndexOf(':');
            if (colon <= 0 || (colon + 1 < trimmed.Length && !char.IsWhiteSpace(trimmed[colon + 1])))
            {
                continue;
            }

            ReadOnlySpan<char> key = trimmed[..colon].Trim();
            ReadOnlySpan<char> rawVal = colon + 1 < trimmed.Length ? trimmed[(colon + 1)..].Trim() : ReadOnlySpan<char>.Empty;
            ReadOnlySpan<char> cleanVal = StripInlineComment(rawVal).Trim();

            if (key.Equals("name", StringComparison.OrdinalIgnoreCase))
            {
                name ??= Unquote(cleanVal);
            }
            else if (key.Equals("version", StringComparison.OrdinalIgnoreCase))
            {
                version ??= Unquote(cleanVal);
            }
            else if (key.Equals("description", StringComparison.OrdinalIgnoreCase))
            {
                if (cleanVal is "|" or "|-" or "|+" or ">" or ">-" or ">+")
                {
                    inBlockDescription = true;
                    blockDesc?.Clear();
                }
                else
                {
                    description ??= Unquote(cleanVal);
                }
            }
            else if (key.Equals("api-version", StringComparison.OrdinalIgnoreCase))
            {
                apiVersion ??= Unquote(cleanVal);
            }
            else if (key.Equals("author", StringComparison.OrdinalIgnoreCase))
            {
                AddAuthorIfValid(Unquote(cleanVal), authors, seenAuthors);
            }
            else if (key.Equals("authors", StringComparison.OrdinalIgnoreCase))
            {
                if (cleanVal.IsEmpty)
                {
                    inAuthorsList = true;
                }
                else if (cleanVal.Length >= 2 && cleanVal[0] == '[' && cleanVal[^1] == ']')
                {
                    ParseInlineList(cleanVal[1..^1], authors, seenAuthors);
                }
                else
                {
                    AddAuthorIfValid(Unquote(cleanVal), authors, seenAuthors);
                }
            }
        }

        if (inBlockDescription && blockDesc is { Length: > 0 })
        {
            description ??= blockDesc.ToString();
        }

        string? authorText = authors.Count > 0 ? string.Join(", ", authors) : null;
        string? mcVersion = !string.IsNullOrWhiteSpace(apiVersion)
            ? MinecraftVersionSemantics.ExtractMinecraftVersionFromText(apiVersion)
            : null;
        return new PluginMetadata(name, version, description, authorText, mcVersion);
    }

    private const int MaxAuthors = 100;

    private static void AddAuthorIfValid(string value, List<string> authors, HashSet<string> seenAuthors)
    {
        if (string.IsNullOrWhiteSpace(value) || authors.Count >= MaxAuthors || !seenAuthors.Add(value))
        {
            return;
        }

        authors.Add(value);
    }

    private enum QuoteState : byte
    {
        None,
        Single,
        Double,
    }

    /// <summary>引號內推進一個字元（單引號 '' 跳脫、雙引號 \ 跳脫）；回傳 true 表示字元屬於引號內</summary>
    private static bool TryConsumeQuoted(ReadOnlySpan<char> text, ref int index, ref QuoteState state)
    {
        char c = text[index];
        switch (state)
        {
            case QuoteState.Single:
                if (c == '\'')
                {
                    if (index + 1 < text.Length && text[index + 1] == '\'')
                    {
                        index++;
                    }
                    else
                    {
                        state = QuoteState.None;
                    }
                }

                return true;
            case QuoteState.Double:
                if (c == '\\')
                {
                    index++;
                }
                else if (c == '"')
                {
                    state = QuoteState.None;
                }

                return true;
            default:
                return false;
        }
    }

    private static QuoteState OpeningQuote(char c) => c switch
    {
        '\'' => QuoteState.Single,
        '"' => QuoteState.Double,
        _ => QuoteState.None,
    };

    private static ReadOnlySpan<char> StripInlineComment(ReadOnlySpan<char> value)
    {
        var state = QuoteState.None;
        for (int i = 0; i < value.Length; i++)
        {
            if (TryConsumeQuoted(value, ref i, ref state))
            {
                continue;
            }

            char c = value[i];
            if (i == 0 && OpeningQuote(c) is var quote and not QuoteState.None)
            {
                state = quote;
            }
            else if (c == '#' && (i == 0 || char.IsWhiteSpace(value[i - 1])))
            {
                return value[..i].TrimEnd();
            }
        }

        return value.TrimEnd();
    }

    /// <summary>去除行內註解後解引號</summary>
    private static string ParseScalar(ReadOnlySpan<char> value) => Unquote(StripInlineComment(value).Trim());

    /// <summary>解析已去除註解與前後空白的純量值（單／雙引號跳脫）</summary>
    private static string Unquote(ReadOnlySpan<char> value)
    {
        if (value.IsEmpty)
        {
            return string.Empty;
        }

        if (value.Length >= 2 && value[0] == '\'' && value[^1] == '\'')
        {
            ReadOnlySpan<char> inner = value[1..^1];
            return inner.Contains('\'') ? inner.ToString().Replace("''", "'", StringComparison.Ordinal) : inner.ToString();
        }

        if (value.Length >= 2 && value[0] == '"' && value[^1] == '"')
        {
            ReadOnlySpan<char> inner = value[1..^1];
            if (!inner.Contains('\\'))
            {
                return inner.ToString();
            }

            var sb = new StringBuilder(inner.Length);
            for (int i = 0; i < inner.Length; i++)
            {
                if (inner[i] == '\\' && i + 1 < inner.Length)
                {
                    char next = inner[++i];
                    sb.Append(next switch
                    {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        '\\' => '\\',
                        '"' => '"',
                        _ => next
                    });
                }
                else
                {
                    sb.Append(inner[i]);
                }
            }

            return sb.ToString();
        }

        return value.ToString();
    }

    private static void ParseInlineList(ReadOnlySpan<char> inner, List<string> target, HashSet<string> seenAuthors)
    {
        var state = QuoteState.None;
        int start = 0;
        for (int i = 0; i < inner.Length; i++)
        {
            if (TryConsumeQuoted(inner, ref i, ref state))
            {
                continue;
            }

            char c = inner[i];
            if (OpeningQuote(c) is var quote and not QuoteState.None && inner[start..i].Trim().IsEmpty)
            {
                state = quote;
            }
            else if (c == ',')
            {
                AddAuthorIfValid(ParseScalar(inner[start..i]), target, seenAuthors);
                start = i + 1;
            }
        }

        AddAuthorIfValid(ParseScalar(inner[start..]), target, seenAuthors);
    }
}
