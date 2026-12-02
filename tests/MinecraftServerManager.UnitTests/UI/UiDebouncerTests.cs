using MinecraftServerManager.Presentation.Services;

namespace MinecraftServerManager.UnitTests.UI;

public sealed class UiDebouncerTests
{
    [Fact]
    public void Schedule_FiresOnceAndStopsTimerAutomatically()
    {
        var ui = new ManualUiService();
        int count = 0;
        using var debouncer = new UiDebouncer(ui, TimeSpan.FromMilliseconds(100), () => count++);

        debouncer.Schedule();
        debouncer.Schedule();
        ui.TickRunningTimers();
        ui.TickRunningTimers();

        Assert.Equal(1, count);
    }

    [Fact]
    public void Stop_BeforeTick_PreventsCallback()
    {
        var ui = new ManualUiService();
        int count = 0;
        using var debouncer = new UiDebouncer(ui, TimeSpan.FromMilliseconds(100), () => count++);

        debouncer.Schedule();
        debouncer.Stop();
        ui.TickRunningTimers();

        Assert.Equal(0, count);
    }
}
