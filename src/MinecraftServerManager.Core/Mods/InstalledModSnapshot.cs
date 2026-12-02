namespace MinecraftServerManager.Core.Mods;

/// <summary>已安裝模組的不可變快照，由相依規劃器建立並可跨執行緒共用</summary>
public abstract class InstalledModSnapshot
{
    protected InstalledModSnapshot()
    {
    }
}
