using MinecraftServerManager.Core.Utilities;

namespace MinecraftServerManager.UnitTests.Utilities;

public sealed class JvmOptionPolicyTests
{
    [Theory]
    [InlineData("@args.txt")]
    [InlineData("\"@args.txt\"")]
    [InlineData("-XX:VMOptionsFile=evil.txt")]
    [InlineData("-XX:OptionsFile=evil.txt")]
    [InlineData("-XX:Flags=.hotspotrc")]
    [InlineData("-javaagent:authlib.jar")]
    [InlineData("-Xrunjdwp:transport=dt_socket")]
    [InlineData("-XX:ErrorFile=C:\\evil.log")]
    [InlineData("-Djava.system.class.loader=evil.Loader")]
    [InlineData("-XX:\"VMOptions\"File=evil.txt")]
    [InlineData("-java'agent':authlib.jar")]
    [InlineData("\"-Dfoo=bar")]
    [InlineData("-Dfoo='bar")]
    public void IsCommandExecutionOption_BlockedOrUnbalancedArgument_ReturnsTrue(string argument)
    {
        Assert.True(JvmOptionPolicy.IsCommandExecutionOption(argument));
        Assert.True(JvmOptionPolicy.IsRejectedCustomArgument(argument));
    }

    [Theory]
    [InlineData("-Dfoo=bar")]
    [InlineData("-Xmx4G")]
    [InlineData("-XX:+UseZGC")]
    [InlineData("'-Dlog.dir=C:/logs'")]
    [InlineData("-Dmsg=don't")]
    [InlineData("\"-Dmsg=don't\"")]
    public void IsCommandExecutionOption_OrdinaryArgument_ReturnsFalse(string argument) =>
        Assert.False(JvmOptionPolicy.IsCommandExecutionOption(argument));

    [Theory]
    [InlineData("-Dlog.dir=C:\\my logs\\", true)]
    [InlineData("-Dlog.dir=C:\\logs\\", false)]
    [InlineData("-Dmsg=hello!", false)]
    [InlineData("-Dname=(test)", false)]
    public void ContainsScriptUnsafeChars_TrailingBackslashOnlyWithWhitespace(string argument, bool expected) =>
        Assert.Equal(expected, JvmOptionPolicy.ContainsScriptUnsafeChars(argument));

    [Fact]
    public void CreateJavaProcessEnvironment_NoOverrides_ClearsInjectedOptions()
    {
        var environment = JvmOptionPolicy.CreateJavaProcessEnvironment();

        Assert.Null(environment["JAVA_TOOL_OPTIONS"]);
        Assert.Null(environment["JDK_JAVA_OPTIONS"]);
        Assert.Null(environment["_JAVA_OPTIONS"]);
        Assert.Null(environment["IBM_JAVA_OPTIONS"]);
        Assert.Null(environment["OPENJ9_JAVA_OPTIONS"]);
    }

    [Theory]
    [InlineData("-XX:LogFile=evil.log")]
    [InlineData("-XX:HeapDumpPath=C:\\temp\\dump.hprof")]
    [InlineData("-XX:CompileCommandFile=cmd.txt")]
    [InlineData("-XX:ArchiveClassesAtExit=app.jsa")]
    [InlineData("-XX:StartFlightRecording=filename=rec.jfr")]
    [InlineData("-Xlog:gc:gc.log")]
    [InlineData("-Xlog:gc:file=gc.log")]
    [InlineData("-Xlog:gc:C:\\logs\\gc.log")]
    [InlineData("-Xlog:all=debug:./out.log")]
    public void IsCommandExecutionOption_WriteToFileAndUnsafeXlog_ReturnsTrue(string argument)
    {
        Assert.True(JvmOptionPolicy.IsCommandExecutionOption(argument));
        Assert.True(JvmOptionPolicy.ContainsCommandExecutionOption($"java {argument} -jar server.jar"));
    }

    [Theory]
    [InlineData("-Xlog:gc*")]
    [InlineData("-Xlog:gc+heap=debug")]
    [InlineData("-Xlog:gc:stdout")]
    [InlineData("-Xlog:gc*:stderr")]
    [InlineData("-Xlog:gc*::time")]
    public void IsCommandExecutionOption_SafeStdoutStderrXlog_ReturnsFalse(string argument)
    {
        Assert.False(JvmOptionPolicy.IsCommandExecutionOption(argument));
        Assert.False(JvmOptionPolicy.ContainsCommandExecutionOption($"java {argument} -jar server.jar"));
    }

    [Fact]
    public void NormalizeJvmArgs_QuotedPathWithSpaces_ReturnsSingleUnquotedToken() =>
        Assert.Equal(["-Xmx4G", "-Dlog.dir=C:/my logs"], JvmOptionPolicy.NormalizeJvmArgs("-Xmx4G \"-Dlog.dir=C:/my logs\""));

    [Fact]
    public void NormalizeJvmArgs_UnclosedQuote_KeepsRawTokenThatIsRejected()
    {
        var tokens = JvmOptionPolicy.NormalizeJvmArgs("-Xmx4G -Dfoo=\"bar baz");

        Assert.Equal(["-Xmx4G", "-Dfoo=\"bar baz"], tokens);
        Assert.True(JvmOptionPolicy.IsCommandExecutionOption(tokens[1]));
    }

    [Theory]
    [InlineData("-Djava.library.path=C:\\evil")]
    [InlineData("--patch-module")]
    [InlineData("--patch-module=java.base=C:\\evil")]
    [InlineData("--upgrade-module-path")]
    [InlineData("--upgrade-module-path=C:\\evil")]
    [InlineData("-XX:SharedArchiveFile=C:\\evil.jsa")]
    [InlineData("-XX:ReplayDataFile=C:\\evil.log")]
    [InlineData("-XX:DumpLoadedClassList=C:\\evil.txt")]
    [InlineData("-XX:FlightRecorderOptions=repository=C:\\evil")]
    public void IsCommandExecutionOption_ExtendedDangerousPrefixes_ReturnsTrue(string option) =>
        Assert.True(JvmOptionPolicy.IsCommandExecutionOption(option));
}

[Collection("EnvironmentVariableCollection")]
public sealed class JvmOptionPolicyEnvironmentTests
{
    [Fact]
    public void CreateServerProcessEnvironment_ClearsSensitiveAndInjectedVariables()
    {
        string? prevMsm = Environment.GetEnvironmentVariable("MSM_TEST_SECRET");
        string? prevGh = Environment.GetEnvironmentVariable("GITHUB_TOKEN");
        try
        {
            Environment.SetEnvironmentVariable("MSM_TEST_SECRET", "1");
            Environment.SetEnvironmentVariable("GITHUB_TOKEN", "ghp_secret");

            var env = JvmOptionPolicy.CreateServerProcessEnvironment(new Dictionary<string, string?> { ["JAVA_HOME"] = @"C:\Java" });

            Assert.Equal(@"C:\Java", env["JAVA_HOME"]);
            Assert.Null(env["MSM_TEST_SECRET"]);
            Assert.Null(env["GITHUB_TOKEN"]);
            Assert.Null(env["OPENJ9_JAVA_OPTIONS"]);
        }
        finally
        {
            Environment.SetEnvironmentVariable("MSM_TEST_SECRET", prevMsm);
            Environment.SetEnvironmentVariable("GITHUB_TOKEN", prevGh);
        }
    }
}
