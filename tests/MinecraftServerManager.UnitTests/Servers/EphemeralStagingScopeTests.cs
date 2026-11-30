using MinecraftServerManager.Infrastructure.Servers;

namespace MinecraftServerManager.UnitTests.Servers;

public sealed class EphemeralStagingScopeTests
{
    [Fact]
    public void TryCommitToTarget_TargetBecameNonEmpty_DisposeKeepsExistingFiles()
    {
        using var root = new TempDirectory("msm-staging-");
        string target = root.CreateSubdirectory("Survival");
        string foreign = Path.Combine(target, "foreign.txt");

        using (var scope = new EphemeralStagingScope(root, target, targetExisted: true, "create-staging"))
        {
            File.WriteAllText(Path.Combine(scope.StableStaging, "server.jar"), "jar");
            File.WriteAllText(foreign, "keep");

            Assert.ThrowsAny<IOException>(() => scope.TryCommitToTarget());
        }

        Assert.True(File.Exists(foreign));
        Assert.False(File.Exists(Path.Combine(target, "server.jar")));
        Assert.Single(Directory.EnumerateFileSystemEntries(root));
    }

    [Fact]
    public void TryCommitToTarget_TargetCreatedExternally_DisposeKeepsExternalDirectory()
    {
        using var root = new TempDirectory("msm-staging-");
        string target = root.Combine("Survival");
        string foreign = Path.Combine(target, "foreign.txt");

        using (var scope = new EphemeralStagingScope(root, target, targetExisted: false, "create-staging"))
        {
            File.WriteAllText(Path.Combine(scope.StableStaging, "server.jar"), "jar");
            Directory.CreateDirectory(target);
            File.WriteAllText(foreign, "keep");

            Assert.False(scope.TryCommitToTarget());
        }

        Assert.True(File.Exists(foreign));
        Assert.Single(Directory.EnumerateFileSystemEntries(root));
    }

    [Fact]
    public void TryCommitToTarget_MovedButNotCompleted_DisposeRestoresEmptyTarget()
    {
        using var root = new TempDirectory("msm-staging-");
        string target = root.CreateSubdirectory("Survival");

        using (var scope = new EphemeralStagingScope(root, target, targetExisted: true, "create-staging"))
        {
            File.WriteAllText(Path.Combine(scope.StableStaging, "server.jar"), "jar");
            Assert.True(scope.TryCommitToTarget());
        }

        Assert.True(Directory.Exists(target));
        Assert.Empty(Directory.EnumerateFileSystemEntries(target));
    }

    [Fact]
    public void Complete_AfterCommit_KeepsCommittedFiles()
    {
        using var root = new TempDirectory("msm-staging-");
        string target = root.Combine("Survival");

        using (var scope = new EphemeralStagingScope(root, target, targetExisted: false, "create-staging"))
        {
            File.WriteAllText(Path.Combine(scope.StableStaging, "server.jar"), "jar");
            Assert.True(scope.TryCommitToTarget());
            scope.Complete();
        }

        Assert.True(File.Exists(Path.Combine(target, "server.jar")));
        Assert.Single(Directory.EnumerateFileSystemEntries(root));
    }
}
