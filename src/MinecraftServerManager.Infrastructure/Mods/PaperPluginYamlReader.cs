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
                    AddAuthorIfValid(ParseScalar(itemSpan), authors);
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
                name ??= ParseScalar(cleanVal);
            }
            else if (key.Equals("version", StringComparison.OrdinalIgnoreCase))
            {
                version ??= ParseScalar(cleanVal);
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
                    description ??= ParseScalar(cleanVal);
                }
            }
            else if (key.Equals("api-version", StringComparison.OrdinalIgnoreCase))
            {
                apiVersion ??= ParseScalar(cleanVal);
            }
            else if (key.Equals("author", StringComparison.OrdinalIgnoreCase))
            {
                AddAuthorIfValid(ParseScalar(cleanVal), authors);
            }
            else if (key.Equals("authors", StringComparison.OrdinalIgnoreCase))
            {
                if (cleanVal.IsEmpty)
                {
                    inAuthorsList = true;
                }
                else if (cleanVal.Length >= 2 && cleanVal[0] == '[' && cleanVal[^1] == ']')
                {
                    ParseInlineList(cleanVal[1..^1], authors);
                }
                else
                {
                    AddAuthorIfValid(ParseScalar(cleanVal), authors);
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

    private static void AddAuthorIfValid(string value, List<string> authors)
    {
        if (string.IsNullOrWhiteSpace(value))
        {
            return;
        }

        foreach (string existing in authors)
        {
            if (string.Equals(existing, value, StringComparison.OrdinalIgnoreCase))
            {
                return;
            }
        }

        authors.Add(value);
    }

    private static ReadOnlySpan<char> StripInlineComment(ReadOnlySpan<char> value)
    {
        bool inSingle = false;
        bool inDouble = false;

        for (int i = 0; i < value.Length; i++)
        {
            char c = value[i];
            if (inSingle)
            {
                if (c == '\'')
                {
                    if (i + 1 < value.Length && value[i + 1] == '\'')
                    {
                        i++;
                    }
                    else
                    {
                        inSingle = false;
                    }
                }
            }
            else if (inDouble)
            {
                if (c == '\\')
                {
                    i++;
                }
                else if (c == '"')
                {
                    inDouble = false;
                }
            }
            else if (i == 0 && c == '\'')
            {
                inSingle = true;
            }
            else if (i == 0 && c == '"')
            {
                inDouble = true;
            }
            else if (c == '#' && (i == 0 || char.IsWhiteSpace(value[i - 1])))
            {
                return value[..i].TrimEnd();
            }
        }

        return value.TrimEnd();
    }

    private static string ParseScalar(ReadOnlySpan<char> value)
    {
        value = StripInlineComment(value).Trim();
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

    private static void ParseInlineList(ReadOnlySpan<char> inner, List<string> target)
    {
        bool inSingle = false;
        bool inDouble = false;
        int start = 0;

        for (int i = 0; i <= inner.Length; i++)
        {
            if (i == inner.Length)
            {
                AddAuthorIfValid(ParseScalar(inner[start..]), target);
                break;
            }

            char c = inner[i];
            if (inSingle)
            {
                if (c == '\'')
                {
                    if (i + 1 < inner.Length && inner[i + 1] == '\'')
                    {
                        i++;
                    }
                    else
                    {
                        inSingle = false;
                    }
                }
            }
            else if (inDouble)
            {
                if (c == '\\')
                {
                    i++;
                }
                else if (c == '"')
                {
                    inDouble = false;
                }
            }
            else if (c == '\'' && inner[start..i].Trim().IsEmpty)
            {
                inSingle = true;
            }
            else if (c == '"' && inner[start..i].Trim().IsEmpty)
            {
                inDouble = true;
            }
            else if (c == ',')
            {
                AddAuthorIfValid(ParseScalar(inner[start..i]), target);
                start = i + 1;
            }
        }
    }
}
