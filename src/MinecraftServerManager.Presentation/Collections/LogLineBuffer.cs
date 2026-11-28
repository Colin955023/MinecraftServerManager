using System.Threading.Channels;

namespace MinecraftServerManager.Presentation.Collections;

/// <summary>主控台記錄緩衝：有界 Channel，滿載捨棄最舊項目，由 UI 計時器批次排出</summary>
public sealed class LogLineBuffer<T>
{
    private readonly Channel<T> _channel;

    /// <summary>建立指定容量之記錄行緩衝</summary>
    public LogLineBuffer(int capacity)
    {
        ArgumentOutOfRangeException.ThrowIfLessThan(capacity, 1);
        _channel = Channel.CreateBounded<T>(new BoundedChannelOptions(capacity)
        {
            FullMode = BoundedChannelFullMode.DropOldest,
            SingleReader = true,
            SingleWriter = false,
        });
    }

    public int Count => _channel.Reader.Count;

    /// <summary>寫入一筆記錄（任意執行緒）</summary>
    public void Post(T line) => _channel.Writer.TryWrite(line);

    /// <summary>捨棄所有待排出行</summary>
    public void Clear() => Skip(int.MaxValue);

    /// <summary>排出最多 <paramref name="maxLines"/> 行至 <paramref name="destination"/>，回傳行數</summary>
    public int DrainTo(List<T> destination, int maxLines = int.MaxValue)
    {
        ArgumentNullException.ThrowIfNull(destination);
        int taken = 0;
        while (taken < maxLines && _channel.Reader.TryRead(out T? line))
        {
            destination.Add(line);
            taken++;
        }

        return taken;
    }

    /// <summary>排出最多高水位筆數至 <paramref name="destination"/>；待處理超過高水位時捨棄較舊者，只排出最新的低水位筆數</summary>
    /// <remarks>超量的舊項目即使排出也會被修剪，直接捨棄，單次 UI 工作量以高水位為上限</remarks>
    public int DrainLatest(List<T> destination, int highWatermark, int lowWatermark)
    {
        ArgumentNullException.ThrowIfNull(destination);
        ArgumentOutOfRangeException.ThrowIfLessThan(highWatermark, 1);
        ArgumentOutOfRangeException.ThrowIfNegative(lowWatermark);
        ArgumentOutOfRangeException.ThrowIfGreaterThan(lowWatermark, highWatermark);

        int pending = Count;
        int maxLines = highWatermark;
        if (pending > highWatermark)
        {
            Skip(pending - lowWatermark);
            maxLines = lowWatermark;
        }

        return DrainTo(destination, maxLines);
    }

    private void Skip(int count)
    {
        for (int i = 0; i < count && _channel.Reader.TryRead(out _); i++)
        {
        }
    }
}
