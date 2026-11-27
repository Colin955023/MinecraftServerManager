using MinecraftServerManager.Infrastructure.Java;

namespace MinecraftServerManager.UnitTests.Java;

public sealed class JavaVersionParserTests
{
    [Fact]
    public void ParseDetails_MissingVersion_ReturnsNull() => Assert.Null(JavaVersionParser.ParseDetails("不是 Java 版本輸出"));

    [Theory]
    [InlineData("openjdk version \"21.0.4\" 2024-07-16\nOpenJDK 64-Bit Server VM Microsoft-9825471", 21, "21.0.4", true, "Microsoft")]
    [InlineData("openjdk version \"17.0.10\" 2024-01-16\nOpenJDK 64-Bit Server VM Temurin-17.0.10+7", 17, "17.0.10", true, "Eclipse Adoptium")]
    [InlineData("openjdk version \"17.0.9\" 2023-10-17 LTS\nOpenJDK 64-Bit Server VM Zulu17.46+19-CA", 17, "17.0.9", true, "Azul Zulu")]
    [InlineData("openjdk version \"21.0.2\" 2024-01-16 LTS\nOpenJDK 64-Bit Server VM Corretto-21.0.2.13.1", 21, "21.0.2", true, "Amazon Corretto")]
    [InlineData("java version \"1.8.0_351\"\nJava(TM) SE Runtime Environment (build 1.8.0_351-b10)\nJava HotSpot(TM) 64-Bit Server VM", 8, "1.8.0_351", true, "Oracle")]
    [InlineData("openjdk version \"1.8.0_345\"\nOpenJDK Runtime Environment\nOpenJDK 32-Bit Client VM", 8, "1.8.0_345", false, "OpenJDK")]
    [InlineData("openjdk version \"25\" 2025-09-16\nOpenJDK 64-Bit Server VM (build 25+36)", 25, "25", true, "OpenJDK")]
    [InlineData("openjdk version \"21-ea\" 2023-06-20\nOpenJDK 64-Bit Server VM Temurin-21+27", 21, "21-ea", true, "Eclipse Adoptium")]
    public void ParseDetails_FullOutput_ReturnsRuntimeDetails(
        string output,
        int expectedMajor,
        string expectedDetailedVersion,
        bool expected64Bit,
        string? expectedVendor)
    {
        var details = JavaVersionParser.ParseDetails(output);
        Assert.NotNull(details);
        Assert.Equal(expectedMajor, details.Value.MajorVersion);
        Assert.Equal(expectedDetailedVersion, details.Value.DetailedVersion);
        Assert.Equal(expected64Bit, details.Value.Is64Bit);
        Assert.Equal(expectedVendor, details.Value.Vendor);
    }
}
