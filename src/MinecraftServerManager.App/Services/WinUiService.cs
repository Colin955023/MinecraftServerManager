using System.Runtime.CompilerServices;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using MinecraftServerManager.App.Views;
using MinecraftServerManager.Core.Ports;
using MinecraftServerManager.Infrastructure.Logging;
using MinecraftServerManager.Presentation.Services;
using MinecraftServerManager.Presentation.ViewModels;

namespace MinecraftServerManager.App.Services;

/// <summary>WinUI 3 介面服務：所有 WinUI 物件一律於 UI 執行緒建立與操作</summary>
public sealed partial class WinUiService : IDialogService, INotificationService, IPickerService, IProgressService, IUiDispatcher, IDisposable
{
    private static readonly ComponentLogger Logger = AppLogging.CreateComponentLogger(nameof(WinUiService));

    private readonly DispatcherQueue _dispatcherQueue;
    private readonly IProcessRunner _processRunner;
    private readonly IAccentColorService _accentColorService;
    private readonly AudioFeedback _audio;
    private readonly Lock _windowLock = new();
    // 模態視窗堆疊：最上層為目前擁有輸入的視窗
    private readonly List<Window> _modalStack = [];
    // 非模態監控視窗：只有在前景作用中時才作為對話框擁有者
    private readonly List<Window> _monitorWindows = [];
    private readonly ConditionalWeakTable<XamlRoot, DialogStackCoordinator> _coordinators = [];
    private Window? _activeMonitorWindow;
    private bool _disposed;

    public WinUiService(DispatcherQueue dispatcherQueue, IProcessRunner processRunner, IAccentColorService accentColorService, AudioFeedback audio)
    {
        ArgumentNullException.ThrowIfNull(dispatcherQueue);
        ArgumentNullException.ThrowIfNull(processRunner);
        ArgumentNullException.ThrowIfNull(accentColorService);
        ArgumentNullException.ThrowIfNull(audio);

        _dispatcherQueue = dispatcherQueue;
        _processRunner = processRunner;
        _accentColorService = accentColorService;
        _audio = audio;
        _accentColorService.AccentColorChanged += OnAccentColorChanged;
    }

    public Window? MainWindow { get; private set; }

    /// <summary>程式主題；變更時同步至所有已開啟視窗的內容與標題列</summary>
    public ElementTheme CurrentTheme
    {
        get;
        set
        {
            if (field == value)
            {
                return;
            }

            field = value;
            RunOnUi(() =>
            {
                foreach (Window window in SnapshotWindows())
                {
                    ApplyWindowTheme(window, value);
                }
            });
        }
    } = ElementTheme.Default;

    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;
        _accentColorService.AccentColorChanged -= OnAccentColorChanged;
    }

    /// <summary>強調色筆刷已於資源字典就地更新，此處只需同步標題列</summary>
    private void OnAccentColorChanged() => RunOnUi(() =>
    {
        foreach (Window window in SnapshotWindows())
        {
            WindowChromeService.ApplyTheme(window.AppWindow, CurrentTheme);
        }
    });

    public void RegisterMainWindow(Window mainWindow)
    {
        ArgumentNullException.ThrowIfNull(mainWindow);
        MainWindow = mainWindow;
    }

    /// <summary>於鎖內複製目前所有開啟中的視窗，供鎖外套用主題</summary>
    private List<Window> SnapshotWindows()
    {
        lock (_windowLock)
        {
            var windows = new List<Window>(_modalStack.Count + _monitorWindows.Count + 1);
            if (MainWindow is not null)
            {
                windows.Add(MainWindow);
            }

            windows.AddRange(_modalStack);
            windows.AddRange(_monitorWindows);
            return windows;
        }
    }

    private static void ApplyWindowTheme(Window window, ElementTheme theme)
    {
        if (window.AppWindow is not null && window.Content is FrameworkElement fe)
        {
            fe.RequestedTheme = theme;
            WindowChromeService.ApplyTheme(window.AppWindow, theme);
        }
    }

    /// <summary>目前擁有輸入的視窗：最上層模態視窗、前景中的監控視窗，否則為主視窗</summary>
    private Window CurrentActiveWindow
    {
        get
        {
            lock (_windowLock)
            {
                for (int i = _modalStack.Count - 1; i >= 0; i--)
                {
                    if (_modalStack[i].AppWindow is null)
                    {
                        _modalStack.RemoveAt(i);
                        continue;
                    }

                    return _modalStack[i];
                }

                if (_activeMonitorWindow?.AppWindow is not null)
                {
                    return _activeMonitorWindow;
                }
            }

            return MainWindow ?? throw new InvalidOperationException("目前無作用中的視窗。");
        }
    }

    private void PushModal(Window window)
    {
        lock (_windowLock)
        {
            _modalStack.Add(window);
        }
    }

    private void PopModal(Window window)
    {
        lock (_windowLock)
        {
            _modalStack.Remove(window);
        }
    }

    private XamlRoot GetCurrentXamlRoot()
    {
        if (CurrentActiveWindow.Content?.XamlRoot is { } root)
        {
            return root;
        }

        if (MainWindow?.Content?.XamlRoot is { } mainRoot)
        {
            return mainRoot;
        }

        throw new InvalidOperationException("無法取得作用中的 XamlRoot。");
    }

    /// <summary>於 UI 執行緒執行非同步作業；已在 UI 執行緒時直接執行</summary>
    private Task<T> RunOnUiAsync<T>(Func<Task<T>> operation)
    {
        if (_dispatcherQueue.HasThreadAccess)
        {
            return operation();
        }

        var tcs = new TaskCompletionSource<T>(TaskCreationOptions.RunContinuationsAsynchronously);
        bool enqueued = _dispatcherQueue.TryEnqueue(async () =>
        {
            try
            {
                tcs.TrySetResult(await operation());
            }
            catch (OperationCanceledException ex)
            {
                tcs.TrySetCanceled(ex.CancellationToken);
            }
            catch (Exception ex)
            {
                tcs.TrySetException(ex);
            }
        });

        if (!enqueued)
        {
            throw new InvalidOperationException("無法派送作業至 UI 執行緒。");
        }

        return tcs.Task;
    }

    public void ActivateMainWindow()
    {
        PostToUi(() =>
        {
            if (MainWindow is not null)
            {
                BringWindowToFront(MainWindow);
            }
        });
    }

    /// <summary>將已開啟的視窗從最小化還原（如有）並帶至前景</summary>
    internal static void BringWindowToFront(Window window)
    {
        if (WindowLayoutHelper.GetOverlappedPresenter(window.AppWindow) is { } presenter &&
            presenter.State == OverlappedPresenterState.Minimized)
        {
            presenter.Restore();
        }

        window.Activate();
    }

    public void ShutdownApplication(int exitCode = 0)
    {
        Environment.ExitCode = exitCode;
        PostToUi(() =>
        {
            Application.Current?.Exit();
        });
    }

    public void RestartApplication()
    {
        string? exePath = Environment.ProcessPath;
        if (!string.IsNullOrWhiteSpace(exePath))
        {
            App.ReleaseSingleInstanceLock();
            try
            {
                _processRunner.StartDetached(new ProcessStartSpec(
                    exePath,
                    [],
                    WorkingDirectory: Path.GetDirectoryName(exePath) ?? AppContext.BaseDirectory,
                    CreateNoWindow: false));
            }
            catch (Exception)
            {
                App.ReacquireSingleInstanceLock();
                throw;
            }
        }

        ShutdownApplication(0);
    }

    public async Task RunWithReleasedSingleInstanceAsync(Func<Task> action)
    {
        ArgumentNullException.ThrowIfNull(action);

        // 須於覆蓋安裝目錄檔案前先在 UI 執行緒釋放單一實體鎖，避免替換 WindowsAppRuntime.dll 後呼叫 WinRT API 觸發 0xc0000409 FastFail
        App.ReleaseSingleInstanceLock();
        try
        {
            await action();
        }
        catch (Exception)
        {
            App.ReacquireSingleInstanceLock();
            throw;
        }
    }

    public void PostToUi(Action action, bool afterLayout = false)
    {
        ArgumentNullException.ThrowIfNull(action);
        // afterLayout：以低優先權排入佇列，確保於版面配置與算繪完成後才執行
        if (!_dispatcherQueue.TryEnqueue(
            afterLayout ? DispatcherQueuePriority.Low : DispatcherQueuePriority.Normal,
            () => action()))
        {
            LogDroppedUiWork();
        }
    }

    public void RunOnUi(Action action)
    {
        ArgumentNullException.ThrowIfNull(action);
        if (_dispatcherQueue.HasThreadAccess)
        {
            action();
        }
        else if (!_dispatcherQueue.TryEnqueue(() => action()))
        {
            LogDroppedUiWork();
        }
    }

    /// <summary>UI 佇列已關閉（程式結束中）時排入的工作會被捨棄，留下紀錄以便追查</summary>
    private static void LogDroppedUiWork() => Logger.Warning("UI 執行緒佇列已關閉，略過排入的 UI 工作");

    public IUiTimer CreateUiTimer(TimeSpan interval, Action tick) =>
        new WinUiTimer(_dispatcherQueue, interval, tick);

    public IMonitorWindow OpenServerMonitor(ServerMonitorViewModel viewModel)
    {
        ArgumentNullException.ThrowIfNull(viewModel);
        var handle = new MonitorWindowHandle(this);
        RunOnUi(() => handle.Attach(CreateMonitorWindow(viewModel)));
        return handle;
    }

    private ServerMonitorWindow CreateMonitorWindow(ServerMonitorViewModel viewModel)
    {
        var window = new ServerMonitorWindow(viewModel, this, CurrentTheme);
        ModalWindowHost.CenterOnParent(window, MainWindow);
        lock (_windowLock)
        {
            _monitorWindows.Add(window);
        }

        // 只有使用者正在操作監控視窗時，由它開出的對話框與選取器才以它為父視窗
        window.Activated += (_, args) =>
        {
            lock (_windowLock)
            {
                if (args.WindowActivationState != WindowActivationState.Deactivated)
                {
                    _activeMonitorWindow = window;
                }
                else if (ReferenceEquals(_activeMonitorWindow, window))
                {
                    _activeMonitorWindow = null;
                }
            }
        };
        window.Closed += (_, _) =>
        {
            lock (_windowLock)
            {
                _monitorWindows.Remove(window);
                if (ReferenceEquals(_activeMonitorWindow, window))
                {
                    _activeMonitorWindow = null;
                }
            }
        };
        window.Activate();
        return window;
    }
}
