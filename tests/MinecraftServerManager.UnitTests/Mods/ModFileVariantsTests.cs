using MinecraftServerManager.Infrastructure.Mods;

namespace MinecraftServerManager.UnitTests.Mods;

public sealed class ModFileVariantsTests : IDisposable
{
    private readonly TempDirectory _temp = new("msm-mod-variants-");

    public void Dispose() => _temp.Dispose();

    [Fact]
    public void TryGetPaths_ValidAndBoundaryCases_BehavesCorrectly()
    {
        string modsDir = _temp.CreateSubdirectory("mods");

        Assert.True(ModFileVariants.TryGetPaths(modsDir, "sodium.jar.disabled", out string? enabled, out string? disabled));
        Assert.Equal(Path.Combine(modsDir, "sodium.jar"), enabled);
        Assert.Equal(Path.Combine(modsDir, "sodium.jar.disabled"), disabled);

        Assert.False(ModFileVariants.TryGetPaths(modsDir, "readme.txt", out _, out _));
        Assert.True(ModFileVariants.TryGetPaths(modsDir, "sodium", out _, out _, requireModExtension: false));
        Assert.False(ModFileVariants.TryGetPaths(modsDir, "", out _, out _, requireModExtension: false));
        Assert.False(ModFileVariants.TryGetPaths(modsDir, ".jar", out _, out _));
        Assert.False(ModFileVariants.TryGetPaths(modsDir, "foo:bar.jar", out _, out _));
        Assert.False(ModFileVariants.TryGetPaths(modsDir, "CON.jar", out _, out _));
    }

    [Fact]
    public void DeleteVariants_RemovesBothEnabledAndDisabledFiles()
    {
        string modsDir = _temp.CreateSubdirectory("mods");
        Assert.True(ModFileVariants.TryGetPaths(modsDir, "lithium.jar", out string? enabled, out string? disabled));
        File.WriteAllText(enabled, "e");
        File.WriteAllText(disabled, "d");

        var (found, allSucceeded) = ModFileVariants.DeleteVariants(modsDir, enabled, disabled);

        Assert.True(found);
        Assert.True(allSucceeded);
        Assert.False(File.Exists(enabled));
        Assert.False(File.Exists(disabled));

        var (Found, AllSucceeded) = ModFileVariants.DeleteVariants(modsDir, enabled, disabled);
        Assert.False(Found);
        Assert.True(AllSucceeded);
    }
}
