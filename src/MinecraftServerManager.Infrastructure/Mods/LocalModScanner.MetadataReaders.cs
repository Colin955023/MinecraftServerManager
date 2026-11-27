using System.IO.Compression;
using System.Text;
using System.Text.Json;
using MinecraftServerManager.Core.Mods;
using MinecraftServerManager.Core.Utilities;
using MinecraftServerManager.Infrastructure.FileSystem;
using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.Infrastructure.Mods;

public sealed partial class LocalModScanner
{
    private static void ParseFabricJson(JsonElement root, LocalModMetadataBuilder meta, ZipArchive archive)
    {
        meta.LoaderType = LoaderFabric;
        meta.SetId(root.GetStringOrNull("id"));

        meta.SetName(root.GetStringOrNull("name"));

        meta.SetVersion(ResolveJarVersion(root.GetStringOrNull("version"), archive));

        meta.SetDescription(root.GetStringOrNull("description"));

        if (root.TryGetProperty("authors", JsonValueKind.Array, out var authorsElem))
        {
            var authors = authorsElem.EnumerateArray()
                .Select(static a => a.GetStringValue() ?? a.GetStringOrNull("name"))
                .Where(static a => !string.IsNullOrWhiteSpace(a))
                .Select(ModHelpers.StripColorAndFormattingCodes);
            meta.Author = string.Join(", ", authors);
        }
        else if (root.GetStringOrNull("authors") is { } author)
        {
            meta.Author = ModHelpers.StripColorAndFormattingCodes(author);
        }

        if (root.TryGetProperty("depends", JsonValueKind.Object, out var dependsElem)
            && dependsElem.TryGetProperty("minecraft", out var mcElem))
        {
            meta.SetMinecraftVersionIfValid(FirstNonEmptyString(mcElem));
        }
    }

    /// <summary>解析 quilt.mod.json（欄位位於 <c>quilt_loader</c> 物件內）</summary>
    private static void ParseQuiltJson(JsonElement root, LocalModMetadataBuilder meta, ZipArchive archive)
    {
        meta.LoaderType = LoaderQuilt;
        if (!root.TryGetProperty("quilt_loader", JsonValueKind.Object, out var loader))
        {
            return;
        }

        meta.SetId(loader.GetStringOrNull("id"));

        meta.SetVersion(ResolveJarVersion(loader.GetStringOrNull("version"), archive));

        if (loader.TryGetProperty("metadata", JsonValueKind.Object, out var metadata))
        {
            meta.SetName(metadata.GetStringOrNull("name"));

            meta.SetDescription(metadata.GetStringOrNull("description"));

            // contributors 為「名稱: 角色」物件
            if (metadata.TryGetProperty("contributors", JsonValueKind.Object, out var contributors))
            {
                meta.Author = string.Join(", ", contributors.EnumerateObject()
                    .Select(static p => ModHelpers.StripColorAndFormattingCodes(p.Name))
                    .Where(static n => !string.IsNullOrWhiteSpace(n)));
            }
        }

        if (loader.TryGetProperty("depends", JsonValueKind.Array, out var depends))
        {
            foreach (var dependency in depends.EnumerateArray())
            {
                if (dependency.ValueKind == JsonValueKind.Object
                    && string.Equals(dependency.GetStringOrNull("id"), "minecraft", StringComparison.OrdinalIgnoreCase)
                    && dependency.TryGetProperty("versions", out var versions))
                {
                    meta.SetMinecraftVersionIfValid(FirstNonEmptyString(versions));
                    break;
                }
            }
        }
    }

    /// <summary>字串值或字串陣列中第一個非空白者</summary>
    private static string? FirstNonEmptyString(JsonElement element)
    {
        if (element.GetStringValue() is { } value)
        {
            return value;
        }

        if (element.ValueKind == JsonValueKind.Array)
        {
            foreach (var item in element.EnumerateArray())
            {
                if (item.GetStringValue() is { } text && !string.IsNullOrWhiteSpace(text))
                {
                    return text;
                }
            }
        }

        return null;
    }

    private static void ParseForgeToml(string content, LocalModMetadataBuilder meta, ZipArchive archive, string loaderType)
    {
        meta.LoaderType = loaderType;

        content = ForgeTomlReader.StripCommentLines(content);
        int depIdx = ForgeTomlReader.FindTableHeader(content, ForgeTomlReader.DependenciesHeader, 0);
        string modSection = depIdx >= 0 ? content[..depIdx] : content;

        string? id = null;
        string? name = null;
        string? v = null;
        string? desc = null;
        string? author = null;

        int idx = 0;
        while (idx < modSection.Length)
        {
            int lineStart = idx;
            int nextNewline = modSection.IndexOf('\n', idx);
            int lineEnd = nextNewline >= 0 ? nextNewline : modSection.Length;

            int pos = lineStart;
            while (pos < lineEnd && (modSection[pos] == ' ' || modSection[pos] == '\t'))
            {
                pos++;
            }

            int eqIdx = -1;
            for (int i = pos; i < lineEnd; i++)
            {
                if (modSection[i] == '=')
                {
                    eqIdx = i;
                    break;
                }
            }

            if (eqIdx > pos)
            {
                ReadOnlySpan<char> keySpan = modSection.AsSpan(pos, eqIdx - pos).Trim();
                int nextIdx = lineEnd + (nextNewline >= 0 ? 1 : 0);
                string? parsedValue = ForgeTomlReader.ExtractValueAt(modSection, eqIdx + 1, ref nextIdx);
                if (parsedValue is not null)
                {
                    if (keySpan.Equals("modId", StringComparison.OrdinalIgnoreCase))
                    {
                        id ??= parsedValue;
                    }
                    else if (keySpan.Equals("displayName", StringComparison.OrdinalIgnoreCase))
                    {
                        name ??= parsedValue;
                    }
                    else if (keySpan.Equals("version", StringComparison.OrdinalIgnoreCase))
                    {
                        v ??= parsedValue;
                    }
                    else if (keySpan.Equals("description", StringComparison.OrdinalIgnoreCase))
                    {
                        desc ??= parsedValue;
                    }
                    else if (keySpan.Equals("authors", StringComparison.OrdinalIgnoreCase))
                    {
                        author ??= parsedValue;
                    }
                }

                idx = nextIdx;
                continue;
            }

            idx = lineEnd + (nextNewline >= 0 ? 1 : 0);
        }

        meta.SetId(id);
        meta.SetName(name);
        meta.SetVersion(v is not null ? ResolveJarVersion(v, archive) : null);
        meta.SetDescription(desc);
        meta.SetAuthor(author);
        meta.SetMinecraftVersionIfValid(ForgeTomlReader.ExtractMinecraftDependency(content));
    }

    private static void ParseLegacyMcModInfo(JsonElement root, LocalModMetadataBuilder meta)
    {
        meta.LoaderType = LoaderForge;

        // v1 為陣列；v2 為 {"modListVersion":2,"modList":[...]}
        JsonElement list = root.TryGetProperty("modList", JsonValueKind.Array, out var modList) ? modList : root;
        JsonElement target = list.ValueKind == JsonValueKind.Array
            ? list.EnumerateArray().FirstOrDefault(static e => e.ValueKind == JsonValueKind.Object)
            : list;
        if (target.ValueKind != JsonValueKind.Object)
        {
            return;
        }

        if (target.GetStringOrNull("modid") is { Length: > 0 } modId)
        {
            meta.Id = ModHelpers.StripColorAndFormattingCodes(modId);
        }

        meta.SetName(target.GetStringOrNull("name"));

        meta.SetVersion(target.GetStringOrNull("version"));

        meta.SetMinecraftVersionIfValid(target.GetStringOrNull("mcversion"));

        meta.SetDescription(target.GetStringOrNull("description"));

        if (target.TryGetProperty("authorList", JsonValueKind.Array, out var authorListElem)
            || target.TryGetProperty("authors", JsonValueKind.Array, out authorListElem))
        {
            var authors = authorListElem.EnumerateArray()
                .Select(static a => a.GetStringValue())
                .Where(static a => !string.IsNullOrWhiteSpace(a))
                .Select(ModHelpers.StripColorAndFormattingCodes);
            meta.Author = string.Join(", ", authors);
        }
    }

    private readonly record struct ManifestInfo(string? EmbeddedPath, string? Title, string? Vendor, string? Version);

    /// <summary>讀取 MANIFEST.MF 的模組中繼資料</summary>
    private static ManifestInfo ReadManifest(ZipArchive archive)
    {
        string? embeddedPath = null;
        string? title = null;
        string? vendor = null;
        string? version = null;

        try
        {
            var entry = archive.GetEntry("META-INF/MANIFEST.MF");
            if (entry is not null && SafeZipArchive.ReadEntryTextBounded(entry, MaxMetadataEntryBytes) is { } text)
            {
                foreach (string line in UnfoldManifestLines(text))
                {
                    int colon = line.IndexOf(':');
                    if (colon <= 0)
                    {
                        continue;
                    }

                    ReadOnlySpan<char> key = line.AsSpan(0, colon).Trim();
                    ReadOnlySpan<char> val = line.AsSpan(colon + 1).Trim();

                    if (key.Equals("Embedded-Dependencies-Mod", StringComparison.OrdinalIgnoreCase))
                    {
                        embeddedPath = val.ToString();
                    }
                    else if (key.Equals("Specification-Title", StringComparison.OrdinalIgnoreCase) ||
                             key.Equals("Implementation-Title", StringComparison.OrdinalIgnoreCase))
                    {
                        title ??= val.ToString();
                    }
                    else if (key.Equals("Specification-Vendor", StringComparison.OrdinalIgnoreCase) ||
                             key.Equals("Implementation-Vendor", StringComparison.OrdinalIgnoreCase))
                    {
                        vendor ??= val.ToString();
                    }
                    else if (key.Equals("Implementation-Version", StringComparison.OrdinalIgnoreCase) &&
                             !val.IsEmpty && !val.Equals("${projectversion}", StringComparison.Ordinal))
                    {
                        version ??= val.ToString();
                    }
                }
            }
        }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            Logger.Warning(ex, "讀取模組 MANIFEST.MF 失敗");
        }

        return new ManifestInfo(embeddedPath, title, vendor, version);
    }

    /// <summary>合併 MANIFEST.MF 續行（以單一空白開頭的行接續上一行）</summary>
    private static List<string> UnfoldManifestLines(string text)
    {
        var lines = new List<string>();
        foreach (ReadOnlySpan<char> line in text.AsSpan().EnumerateLines())
        {
            if (line.StartsWith(' ') && lines.Count > 0)
            {
                lines[^1] += line[1..].ToString();
            }
            else if (!line.IsEmpty)
            {
                lines.Add(line.ToString());
            }
        }

        return lines;
    }

    private static void ParsePaperPluginYaml(string content, LocalModMetadataBuilder meta)
    {
        meta.LoaderType = LoaderPaper;
        if (string.IsNullOrWhiteSpace(content))
        {
            return;
        }

        string? name = null;
        string? version = null;
        string? description = null;
        string? apiVersion = null;
        var authors = new List<string>();
        bool inAuthorsList = false;
        bool inBlockDescription = false;
        var blockDescLines = new List<string>();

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
                    blockDescLines.Add(trimmed.ToString());
                    continue;
                }

                if (blockDescLines.Count > 0)
                {
                    description ??= string.Join(" ", blockDescLines);
                }

                inBlockDescription = false;
            }

            if (inAuthorsList)
            {
                if (trimmed[0] == '-' && (trimmed.Length == 1 || char.IsWhiteSpace(trimmed[1])))
                {
                    ReadOnlySpan<char> itemSpan = trimmed.Length > 1 ? trimmed[1..].Trim() : ReadOnlySpan<char>.Empty;
                    string itemVal = ParseYamlScalar(itemSpan);
                    if (!string.IsNullOrWhiteSpace(itemVal))
                    {
                        authors.Add(itemVal);
                    }

                    continue;
                }

                if (indent > 0)
                {
                    inAuthorsList = false;
                    continue;
                }

                inAuthorsList = false;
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
            ReadOnlySpan<char> cleanVal = StripYamlInlineComment(rawVal).Trim();

            if (key.Equals("name", StringComparison.OrdinalIgnoreCase))
            {
                name ??= ParseYamlScalar(cleanVal);
            }
            else if (key.Equals("version", StringComparison.OrdinalIgnoreCase))
            {
                version ??= ParseYamlScalar(cleanVal);
            }
            else if (key.Equals("description", StringComparison.OrdinalIgnoreCase))
            {
                if (cleanVal is "|" or "|-" or "|+" or ">" or ">-" or ">+")
                {
                    inBlockDescription = true;
                    blockDescLines.Clear();
                }
                else
                {
                    description ??= ParseYamlScalar(cleanVal);
                }
            }
            else if (key.Equals("api-version", StringComparison.OrdinalIgnoreCase))
            {
                apiVersion ??= ParseYamlScalar(cleanVal);
            }
            else if (key.Equals("author", StringComparison.OrdinalIgnoreCase))
            {
                string singleAuthor = ParseYamlScalar(cleanVal);
                if (!string.IsNullOrWhiteSpace(singleAuthor))
                {
                    authors.Add(singleAuthor);
                }
            }
            else if (key.Equals("authors", StringComparison.OrdinalIgnoreCase))
            {
                if (cleanVal.IsEmpty)
                {
                    inAuthorsList = true;
                }
                else if (cleanVal.Length >= 2 && cleanVal[0] == '[' && cleanVal[^1] == ']')
                {
                    ParseYamlInlineList(cleanVal[1..^1], authors);
                }
                else
                {
                    string single = ParseYamlScalar(cleanVal);
                    if (!string.IsNullOrWhiteSpace(single))
                    {
                        authors.Add(single);
                    }
                }
            }
        }

        if (inBlockDescription && blockDescLines.Count > 0)
        {
            description ??= string.Join(" ", blockDescLines);
        }

        if (!string.IsNullOrWhiteSpace(name))
        {
            meta.SetId(name);
            meta.SetName(name);
        }

        meta.SetVersion(version);
        meta.SetDescription(description);

        if (authors.Count > 0)
        {
            meta.SetAuthor(string.Join(", ", authors.Distinct(StringComparer.OrdinalIgnoreCase)));
        }

        if (!string.IsNullOrWhiteSpace(apiVersion)
            && MinecraftVersionSemantics.ExtractMinecraftVersionFromText(apiVersion) is { } mcVer)
        {
            meta.SetMinecraftVersionIfValid(mcVer);
        }
    }

    private static ReadOnlySpan<char> StripYamlInlineComment(ReadOnlySpan<char> value)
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
            else
            {
                if (i == 0 && c == '\'')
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
        }

        return value.TrimEnd();
    }

    private static string ParseYamlScalar(ReadOnlySpan<char> value)
    {
        value = StripYamlInlineComment(value).Trim();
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
                    char next = inner[i + 1];
                    sb.Append(next switch
                    {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        '\\' => '\\',
                        '"' => '"',
                        _ => next
                    });
                    i++;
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

    private static void ParseYamlInlineList(ReadOnlySpan<char> inner, List<string> target)
    {
        bool inSingle = false;
        bool inDouble = false;
        int start = 0;

        for (int i = 0; i <= inner.Length; i++)
        {
            if (i == inner.Length)
            {
                AddInlineItem(inner[start..], target);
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
            else
            {
                if (c == '\'' && inner[start..i].Trim().IsEmpty)
                {
                    inSingle = true;
                }
                else if (c == '"' && inner[start..i].Trim().IsEmpty)
                {
                    inDouble = true;
                }
                else if (c == ',')
                {
                    AddInlineItem(inner[start..i], target);
                    start = i + 1;
                }
            }
        }

        static void AddInlineItem(ReadOnlySpan<char> segment, List<string> list)
        {
            string item = ParseYamlScalar(segment);
            if (!string.IsNullOrWhiteSpace(item))
            {
                list.Add(item);
            }
        }
    }

    private static string? DetectLoaderDisplayNameFromText(string text)
    {
        if (string.IsNullOrWhiteSpace(text))
        {
            return null;
        }

        // NeoForge 須先於 Forge 判斷（名稱包含 forge）
        foreach (string loader in KnownLoaderDisplayNames)
        {
            if (text.Contains(loader, StringComparison.OrdinalIgnoreCase))
            {
                return loader;
            }
        }

        return null;
    }
}
