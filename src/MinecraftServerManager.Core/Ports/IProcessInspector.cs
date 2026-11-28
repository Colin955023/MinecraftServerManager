namespace MinecraftServerManager.Core.Ports;

/// <summary>既有行程查詢與終止抽象介面（供遺留伺服器行程偵測使用）</summary>
public interface IProcessInspector
{
    /// <summary>查詢行程啟動時間（UTC 位移），區分不存在與拒絕存取</summary>
    public ProcessStartTime QueryStartTime(int pid);

    /// <summary>強制終止指定 PID 的行程及其子行程；終止前重新比對啟動時間，行程已不存在或 PID 已被重用皆視為成功且不終止</summary>
    public bool KillProcessTree(int pid, DateTimeOffset expectedStartUtc, TimeSpan tolerance);
}
