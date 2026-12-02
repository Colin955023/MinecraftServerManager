using MinecraftServerManager.Core.Ports;

namespace MinecraftServerManager.Presentation.Services;

/// <summary>進度視窗工作階段；Dispose 時關閉視窗</summary>
public interface IProgressSession<TReport> : IDisposable
{
    public IProgress<TReport> Progress { get; }
}

/// <summary>作業進度視窗；Dispose 時關閉視窗</summary>
public interface IOperationProgress : IDisposable
{
    public void UpdateProgress(int current, int total, string message);
}

/// <summary>非同步作業進度視窗服務</summary>
public interface IProgressService
{
    public IProgressSession<ServerBackupProgressReport> ShowServerBackupProgress(string serverName, bool isRestore = false);

    public IProgressSession<ServerImportProgressReport> ShowServerImportProgress(string serverName);

    public IProgressSession<ServerCreationProgressReport> ShowServerCreationProgress(string serverName);

    public IOperationProgress ShowOperationProgress(string title, string initialMessage);
}
