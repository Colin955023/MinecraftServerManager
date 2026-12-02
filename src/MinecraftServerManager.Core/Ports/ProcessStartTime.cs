namespace MinecraftServerManager.Core.Ports;

/// <summary>行程啟動時間查詢狀態</summary>
public enum ProcessStartTimeStatus
{
    /// <summary>行程存活且取得啟動時間</summary>
    Found,

    /// <summary>行程不存在或已結束</summary>
    NotFound,

    /// <summary>行程存在但無權限讀取</summary>
    AccessDenied,
}

/// <summary>行程啟動時間查詢結果；僅 <see cref="ProcessStartTimeStatus.Found"/> 時有值</summary>
public readonly record struct ProcessStartTime(ProcessStartTimeStatus Status, DateTimeOffset? Value)
{
    public static ProcessStartTime NotFound => new(ProcessStartTimeStatus.NotFound, null);

    public static ProcessStartTime AccessDenied => new(ProcessStartTimeStatus.AccessDenied, null);

    public static ProcessStartTime Found(DateTimeOffset value) => new(ProcessStartTimeStatus.Found, value);
}
