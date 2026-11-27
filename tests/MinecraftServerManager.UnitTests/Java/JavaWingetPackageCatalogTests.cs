using MinecraftServerManager.Infrastructure.Java;

namespace MinecraftServerManager.UnitTests.Java;

public sealed class JavaWingetPackageCatalogTests
{
    [Theory]
    [InlineData("Microsoft", 11, new[] { "Microsoft.OpenJDK.11" })]
    [InlineData("Microsoft", 21, new[] { "Microsoft.OpenJDK.21" })]
    [InlineData("microsoft openjdk", 17, new[] { "Microsoft.OpenJDK.17" })]
    [InlineData("Oracle", 8, new[] { "Oracle.JavaRuntimeEnvironment" })]
    [InlineData("Oracle", 17, new[] { "Oracle.JDK.17" })]
    [InlineData("Oracle", 21, new[] { "Oracle.JDK.21" })]
    [InlineData("Eclipse Adoptium", 8, new[] { "EclipseAdoptium.Temurin.8.JDK", "EclipseAdoptium.Temurin.8.JRE" })]
    [InlineData("Eclipse Adoptium", 21, new[] { "EclipseAdoptium.Temurin.21.JDK", "EclipseAdoptium.Temurin.21.JRE" })]
    [InlineData("Azul Zulu", 17, new[] { "Azul.Zulu.17.JDK", "Azul.Zulu.17.JRE" })]
    [InlineData("Amazon Corretto", 21, new[] { "Amazon.Corretto.21.JDK" })]
    [InlineData("BellSoft Liberica", 21, new[] { "BellSoft.LibericaJDK.21" })]
    [InlineData("IBM Semeru", 21, new[] { "IBM.Semeru.21.JDK" })]
    public void GetCandidatePackageIds_KnownVendorAndVersion_ReturnsExpectedIds(
        string vendor,
        int majorVersion,
        string[] expectedIds)
    {
        var actual = JavaWingetPackageCatalog.GetCandidatePackageIds(vendor, majorVersion);
        Assert.Equal(expectedIds, actual);
    }

    [Theory]
    [InlineData(null, 21)]
    [InlineData("", 21)]
    [InlineData("   ", 21)]
    [InlineData("OpenJDK", 21)]
    [InlineData("GraalVM", 21)]
    [InlineData("Microsoft", 8)]
    [InlineData("Oracle", 11)]
    [InlineData("Eclipse Adoptium", 0)]
    [InlineData("Azul Zulu", -1)]
    public void GetCandidatePackageIds_UnsupportedOrInvalid_ReturnsEmpty(string? vendor, int majorVersion)
    {
        var actual = JavaWingetPackageCatalog.GetCandidatePackageIds(vendor, majorVersion);
        Assert.Empty(actual);
    }

    [Theory]
    [InlineData("Microsoft.OpenJDK.21", true)]
    [InlineData("Oracle.JavaRuntimeEnvironment", true)]
    [InlineData("EclipseAdoptium.Temurin.21.JDK", true)]
    [InlineData("Vendor_1.Pkg-2", true)]
    [InlineData(null, false)]
    [InlineData("", false)]
    [InlineData("   ", false)]
    [InlineData("-Microsoft.OpenJDK.21", false)]
    [InlineData("Microsoft..OpenJDK.21", false)]
    [InlineData("Microsoft.OpenJDK.21 --force", false)]
    [InlineData("Microsoft.OpenJDK.21;calc", false)]
    [InlineData("Microsoft.OpenJDK.21&whoami", false)]
    [InlineData("Microsoft.OpenJDK.21|more", false)]
    [InlineData("Microsoft/OpenJDK", false)]
    public void IsValidPackageId_VariousInputs_EnforcesStrictWhitelist(string? packageId, bool expectedValid) =>
        Assert.Equal(expectedValid, JavaWingetPackageCatalog.IsValidPackageId(packageId));
}
