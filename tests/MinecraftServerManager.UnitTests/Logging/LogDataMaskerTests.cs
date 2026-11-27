namespace MinecraftServerManager.UnitTests.Logging;

public sealed class LogDataMaskerTests
{
    [Fact]
    public void Mask_PasswordsAndTokens_HidesSecrets()
    {
        string input = "連線字串包含 password=mySecretPassword123 與 token=xyz890 以及 Bearer eyJhbGciOiJIUzI1Ni";
        string masked = LogDataMasker.Mask(input);

        Assert.DoesNotContain("mySecretPassword123", masked, StringComparison.Ordinal);
        Assert.DoesNotContain("xyz890", masked, StringComparison.Ordinal);
        Assert.DoesNotContain("eyJhbGciOiJIUzI1Ni", masked, StringComparison.Ordinal);
        Assert.Contains("password=***", masked, StringComparison.Ordinal);
        Assert.Contains("token=***", masked, StringComparison.Ordinal);
        Assert.Contains("Bearer ***", masked, StringComparison.OrdinalIgnoreCase);
    }

    [Theory]
    [InlineData("rcon.password=SuperSecret123", "rcon.password=***")]
    [InlineData("rcon.password = SuperSecret123", "rcon.password = ***")]
    [InlineData("rcon_password=SuperSecret123", "rcon_password=***")]
    [InlineData("rcon-password=SuperSecret123", "rcon-password=***")]
    [InlineData("rconpass=SuperSecret123", "rconpass=***")]
    [InlineData("rcon-pass=SuperSecret123", "rcon-pass=***")]
    [InlineData("RCON_PASSWORD: SuperSecret123", "RCON_PASSWORD: ***")]
    [InlineData("\"rcon.password\": \"SuperSecret123\"", "\"rcon.password\": \"***\"")]
    public void Mask_RconPasswords_HidesSecrets(string input, string expected)
    {
        string masked = LogDataMasker.Mask(input);

        Assert.DoesNotContain("SuperSecret123", masked, StringComparison.Ordinal);
        Assert.Equal(expected, masked);
    }

    [Fact]
    public void Mask_EmptyRconPasswordInMultilineProperties_PreservesSubsequentLines()
    {
        string input = "enable-rcon=true\r\nrcon.password=\r\nmotd=Welcome";
        string masked = LogDataMasker.Mask(input);

        Assert.Equal(input, masked);
    }
}
