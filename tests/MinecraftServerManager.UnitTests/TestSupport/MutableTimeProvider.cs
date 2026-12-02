namespace MinecraftServerManager.UnitTests.TestSupport;

/// <summary>可手動推進目前時間的時間來源</summary>
internal sealed class MutableTimeProvider(DateTimeOffset start) : TimeProvider
{
    private DateTimeOffset _now = start;

    public override DateTimeOffset GetUtcNow() => _now;

    public void Advance(TimeSpan duration) => _now += duration;
}
