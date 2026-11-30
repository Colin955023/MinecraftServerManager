using MinecraftServerManager.Infrastructure.Utilities;

namespace MinecraftServerManager.UnitTests.Utilities;

[Collection("EnvironmentVariableCollection")]
public sealed class RuntimePathsTests
{
    private const string UserDataVariable = "MSM_USER_DATA_DIR";

    [Fact]
    public void GetUserDataDir_AbsoluteOverride_ReturnsNormalizedPathAndDerivedDirectories()
    {
        using var temp = new TempDirectory("msm-unittest-data-");
        using var scoped = new ScopedEnvironmentVariable(UserDataVariable, "  " + temp.Combine("sub", "..", "data") + "  ");
        string expected = temp.Combine("data");

        Assert.Equal(expected, RuntimePaths.GetUserDataDir());
        Assert.Equal(Path.Combine(expected, "Logs"), RuntimePaths.GetLogDir());
        Assert.Equal(Path.Combine(expected, "Cache"), RuntimePaths.GetCacheDir());
    }

    [Theory]
    [InlineData("relative\\data")]
    [InlineData("\\rooted-without-drive")]
    [InlineData("C:relative")]
    public void GetUserDataDir_NonFullyQualifiedOverride_Throws(string value)
    {
        using var scoped = new ScopedEnvironmentVariable(UserDataVariable, value);
        Assert.Throws<InvalidOperationException>(RuntimePaths.GetUserDataDir);
    }
}
