using MinecraftServerManager.Presentation.Collections;

namespace MinecraftServerManager.Presentation.ViewModels;

/// <summary>線上玩家名單追蹤器：從日誌解析玩家進出與 /list 回應並維護線上清單</summary>
public sealed class OnlinePlayerTracker
{
    private const int DefaultMaxPlayers = 20;

    public OnlinePlayerTracker(BulkObservableCollection<string> onlinePlayers)
    {
        ArgumentNullException.ThrowIfNull(onlinePlayers);
        OnlinePlayers = onlinePlayers;
    }

    public BulkObservableCollection<string> OnlinePlayers { get; }

    public int MaxPlayers { get; private set; } = DefaultMaxPlayers;

    public string SummaryText => $"{OnlinePlayers.Count} / {MaxPlayers}";

    /// <summary>設定最大玩家人數上限</summary>
    public void SetMaxPlayers(int maxPlayers)
    {
        if (maxPlayers > 0)
        {
            MaxPlayers = maxPlayers;
        }
    }

    /// <summary>於背景執行緒解析日誌行的玩家事件；無關聯事件回傳 null</summary>
    public static PlayerLogEvent? Parse(string line)
    {
        if (string.IsNullOrWhiteSpace(line))
        {
            return null;
        }

        if (ServerPlayerLogParser.TryParsePlayerList(line) is { } list)
        {
            return new PlayerLogEvent(PlayerLogEventKind.PlayerList, null, list.Players, list.OnlineCount, list.MaxPlayers);
        }

        if (ServerPlayerLogParser.TryParseJoin(line) is { } joined)
        {
            return new PlayerLogEvent(PlayerLogEventKind.Joined, joined, null, null, null);
        }

        if (ServerPlayerLogParser.TryParseLeave(line) is { } left)
        {
            return new PlayerLogEvent(PlayerLogEventKind.Left, left, null, null, null);
        }

        return null;
    }

    /// <summary>於 UI 執行緒套用已解析的玩家事件；清單或人數文字有更新時回傳對應摘要字串</summary>
    public string? Apply(PlayerLogEvent evt)
    {
        switch (evt.Kind)
        {
            case PlayerLogEventKind.PlayerList:
                if (evt.MaxPlayers is int max)
                {
                    MaxPlayers = max;
                }

                OnlinePlayers.ReplaceAll(evt.Players!);
                return $"{evt.OnlineCount} / {MaxPlayers}";

            case PlayerLogEventKind.Joined:
                if (IndexOfPlayer(evt.PlayerName!) < 0)
                {
                    OnlinePlayers.Add(evt.PlayerName!);
                    return SummaryText;
                }

                return null;

            case PlayerLogEventKind.Left:
                int index = IndexOfPlayer(evt.PlayerName!);
                if (index >= 0)
                {
                    OnlinePlayers.RemoveAt(index);
                    return SummaryText;
                }

                return null;

            default:
                return null;
        }
    }

    /// <summary>清空線上名單並回傳更新後的人數摘要</summary>
    public string Clear()
    {
        OnlinePlayers.Clear();
        return SummaryText;
    }

    private int IndexOfPlayer(string player)
    {
        for (int i = 0; i < OnlinePlayers.Count; i++)
        {
            if (string.Equals(OnlinePlayers[i], player, StringComparison.OrdinalIgnoreCase))
            {
                return i;
            }
        }

        return -1;
    }
}

public enum PlayerLogEventKind
{
    PlayerList,
    Joined,
    Left,
}

public readonly record struct PlayerLogEvent(
    PlayerLogEventKind Kind,
    string? PlayerName,
    IReadOnlyList<string>? Players,
    string? OnlineCount,
    int? MaxPlayers);
