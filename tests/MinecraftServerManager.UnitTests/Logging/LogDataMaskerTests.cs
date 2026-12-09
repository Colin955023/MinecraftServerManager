namespace MinecraftServerManager.UnitTests.Logging;

public sealed class LogDataMaskerTests
{
    [Fact]
    public void Mask_NoSensitiveContent_ReturnsSameInstance()
    {
        const string message = "Server started on port 25565 with 4 players";

        Assert.Same(message, LogDataMasker.Mask(message));
    }

    [Theory]
    [InlineData("connect https://example.com/path@v2", "connect https://example.com/path@v2")]
    [InlineData("api_key=abc123", "api_key=***")]
    [InlineData("Authorization: Bearer xyz", "Authorization: ***")]
    public void Mask_PerRegexKeywordGate_StillMasksMatches(string input, string expected) =>
        Assert.Equal(expected, LogDataMasker.Mask(input));

    [Theory]
    [InlineData("password=\"my secret pass\" next", "password=\"***\" next")]
    [InlineData("{\"token\": \"a b c\"}", "{\"token\": \"***\"}")]
    [InlineData("secret='two words'", "secret='***'")]
    public void Mask_QuotedValueWithSpaces_MasksWholeValue(string input, string expected) =>
        Assert.Equal(expected, LogDataMasker.Mask(input));

    [Fact]
    public void Mask_RconPasswordPropertyWithSpaces_MasksToEndOfLine()
    {
        string masked = LogDataMasker.Mask("motd=Hello\nrcon.password=my rcon pass\nserver-port=25565");

        Assert.Equal("motd=Hello\nrcon.password=***\nserver-port=25565", masked);
    }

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

    [Theory]
    [InlineData("auth=my-secret-value", "my-secret-value")]
    [InlineData("token ghp_abcdefghijklmnopqrstuvwxyz123456", "ghp_abcdefghijklmnopqrstuvwxyz123456")]
    [InlineData("github_pat_11ABCDEFG0123456789_abcdefghijklmnop", "github_pat_11ABCDEFG0123456789_abcdefghijklmnop")]
    [InlineData("gho_1234567890abcdefghijklmnop", "gho_1234567890abcdefghijklmnop")]
    public void Mask_AuthAndGitHubTokens_RedactsSecrets(string input, string secret)
    {
        string masked = LogDataMasker.Mask(input);

        Assert.DoesNotContain(secret, masked, StringComparison.Ordinal);
        Assert.Contains("***", masked, StringComparison.Ordinal);
    }
}
