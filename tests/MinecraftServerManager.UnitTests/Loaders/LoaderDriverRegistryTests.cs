using MinecraftServerManager.Domain.Servers;
using MinecraftServerManager.Infrastructure.Loaders.Drivers;

namespace MinecraftServerManager.UnitTests.Loaders;

public sealed class LoaderDriverRegistryTests
{
    [Fact]
    public void DefaultRegistry_RegistersAllFiveCreatableLoaders()
    {
        var registry = LoaderDriverRegistry.Default;

        foreach (var descriptor in LoaderDescriptor.CreatableLoaders)
        {
            Assert.True(registry.TryGet(descriptor.Kind, out var driver));
            Assert.Equal(descriptor.Kind, driver.Kind);
        }

        Assert.False(registry.TryGet(LoaderKind.Vanilla, out _));
        Assert.False(registry.TryGet(LoaderKind.Unknown, out _));
        Assert.Throws<NotSupportedException>(() => registry.GetRequired(LoaderKind.Vanilla));
        Assert.Throws<NotSupportedException>(() => registry.GetRequired(LoaderKind.Unknown));
    }

    [Theory]
    [InlineData(LoaderKind.Paper, "https://fill-data.papermc.io/v1/paper.jar", "https://evil.example.com/a.jar")]
    [InlineData(LoaderKind.Fabric, "https://maven.fabricmc.net/net/fabricmc/installer.jar", "https://evil.example.com/a.jar")]
    [InlineData(LoaderKind.Quilt, "https://maven.quiltmc.org/repository/release/quilt.jar", "https://evil.example.com/a.jar")]
    [InlineData(LoaderKind.Forge, "https://files.minecraftforge.net/maven/forge.jar", "https://evil.example.com/a.jar")]
    [InlineData(LoaderKind.NeoForge, "https://maven.neoforged.net/releases/neoforge.jar", "https://evil.example.com/a.jar")]
    public void Drivers_EnforceLoaderSpecificRedirectHostWhitelists(LoaderKind kind, string allowedUrl, string blockedUrl)
    {
        var driver = LoaderDriverRegistry.Default.GetRequired(kind);

        Assert.True(driver.RedirectPolicy.IsAllowed(new Uri(allowedUrl)));
        Assert.False(driver.RedirectPolicy.IsAllowed(new Uri(blockedUrl)));
    }
}
