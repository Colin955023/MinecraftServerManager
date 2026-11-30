using System.Runtime.InteropServices;
using Microsoft.UI;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using MinecraftServerManager.Presentation.Services;
using Windows.Graphics;
using WinRT;
using WinRT.Interop;

namespace MinecraftServerManager.App.Services;

/// <summary>視窗版面共用入口：DPI 查詢、置中與工作區夾限</summary>
public static partial class WindowLayoutHelper
{
    private const double DefaultDpi = 96.0;
    private const int MdtEffectiveDpi = 0;

    [LibraryImport("user32.dll")]
    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    private static partial uint GetDpiForWindow(IntPtr hwnd);

    [LibraryImport("shcore.dll")]
    [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
    private static partial int GetDpiForMonitor(IntPtr hmonitor, int dpiType, out uint dpiX, out uint dpiY);

    /// <summary>取得視窗目前的 DPI 縮放比例（96 DPI = 1.0）</summary>
    public static double GetScale(Window window)
    {
        ArgumentNullException.ThrowIfNull(window);
        uint dpi = GetDpiForWindow(WindowNative.GetWindowHandle(window));
        return dpi > 0 ? dpi / DefaultDpi : 1.0;
    }

    /// <summary>取得螢幕的 DPI 縮放比例；查詢失敗時回傳 1.0</summary>
    public static double GetScale(DisplayArea displayArea)
    {
        ArgumentNullException.ThrowIfNull(displayArea);
        IntPtr monitor = Win32Interop.GetMonitorFromDisplayId(displayArea.DisplayId);
        return GetDpiForMonitor(monitor, MdtEffectiveDpi, out uint dpiX, out _) == 0 && dpiX > 0 ? dpiX / DefaultDpi : 1.0;
    }

    /// <summary>取得 AppWindow 目前的實體像素位置與大小</summary>
    public static RectInt32 GetBounds(AppWindow appWindow)
    {
        ArgumentNullException.ThrowIfNull(appWindow);
        return new RectInt32(appWindow.Position.X, appWindow.Position.Y, appWindow.Size.Width, appWindow.Size.Height);
    }

    /// <summary>依儲存的實體座標（左上角）與邏輯尺寸，以標題列中心點找出所屬螢幕並以其 DPI 換算還原範圍；標題列不可見時回傳 null</summary>
    public static (RectInt32 Bounds, double Scale)? ResolveRestoreBounds(IReadOnlyList<DisplayMetrics> displays, int x, int y, int widthDip, int heightDip) =>
        WindowLayoutMath.ResolveRestoreBounds(displays, x, y, widthDip, heightDip);

    /// <summary>取得全部螢幕的外框、工作區與 DPI 縮放比例</summary>
    public static List<DisplayMetrics> GetDisplays()
    {
        // 裁剪發布下 IVectorView<DisplayArea> 的列舉介面無法建立（InvalidCastException），只能以索引存取
        var areas = DisplayArea.FindAll();
        int count = areas.Count;
        var displays = new List<DisplayMetrics>(count);
        for (int i = 0; i < count; i++)
        {
            var area = areas[i];
            displays.Add(new DisplayMetrics(area.OuterBounds, area.WorkArea, GetScale(area)));
        }

        return displays;
    }

    /// <summary>依縮放比例（未指定時取視窗 DPI）調整為指定的邏輯尺寸</summary>
    public static void ResizeToDip(Window window, int widthDip, int heightDip, double? scale = null)
    {
        double s = scale ?? GetScale(window);
        window.AppWindow.Resize(new SizeInt32(WindowLayoutMath.ToPixels(widthDip, s), WindowLayoutMath.ToPixels(heightDip, s)));
    }

    /// <summary>取得重疊式展示器；NativeAOT 下 Presenter 僅投影為基底型別，須依 Kind 判斷後以 QueryInterface 轉型</summary>
    public static OverlappedPresenter? GetOverlappedPresenter(AppWindow appWindow) =>
        appWindow.Presenter is { Kind: AppWindowPresenterKind.Overlapped } presenter ? presenter.As<OverlappedPresenter>() : null;

    /// <summary>依縮放比例（未指定時取視窗 DPI）設定可調整的最小邏輯尺寸</summary>
    public static void SetMinimumSizeDip(Window window, int widthDip, int heightDip, double? scale = null)
    {
        if (GetOverlappedPresenter(window.AppWindow) is { } presenter)
        {
            double s = scale ?? GetScale(window);
            presenter.PreferredMinimumWidth = WindowLayoutMath.ToPixels(widthDip, s);
            presenter.PreferredMinimumHeight = WindowLayoutMath.ToPixels(heightDip, s);
        }
    }

    /// <summary>計算將指定尺寸置中於參考矩形之座標，並夾限於螢幕工作區內</summary>
    public static PointInt32 CenterWithin(RectInt32 reference, RectInt32 workArea, int width, int height) =>
        WindowLayoutMath.CenterWithin(reference, workArea, width, height);
}
