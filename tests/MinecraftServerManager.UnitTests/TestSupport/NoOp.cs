using System.Diagnostics.CodeAnalysis;
using System.Reflection;

namespace MinecraftServerManager.UnitTests.TestSupport;

/// <summary>測試用不做事替身產生器：所有方法回傳預設值</summary>
internal static class NoOp
{
    public static T Create<T>() where T : class => DispatchProxy.Create<T, NoOpProxy>();

    [SuppressMessage("Performance", "CA1852:Seal internal types", Justification = "DispatchProxy 衍生類型必須為非密封以供執行期產生代理類別")]
    private class NoOpProxy : DispatchProxy
    {
        protected override object? Invoke(MethodInfo? targetMethod, object?[]? args)
        {
            Type returnType = targetMethod?.ReturnType ?? typeof(void);
            if (returnType == typeof(void))
            {
                return null;
            }

            if (returnType == typeof(Task))
            {
                return Task.CompletedTask;
            }

            if (returnType.IsGenericType && returnType.GetGenericTypeDefinition() == typeof(Task<>))
            {
                Type resultType = returnType.GetGenericArguments()[0];
                return typeof(Task)
                    .GetMethod(nameof(Task.FromResult))!
                    .MakeGenericMethod(resultType)
                    .Invoke(null, [DefaultFor(resultType)]);
            }

            return DefaultFor(returnType);
        }

        private static object? DefaultFor(Type type)
        {
            if (type == typeof(string))
            {
                return string.Empty;
            }

            if (type.IsGenericType)
            {
                Type definition = type.GetGenericTypeDefinition();
                Type[] arguments = type.GetGenericArguments();
                if (definition == typeof(IReadOnlyList<>) || definition == typeof(IReadOnlyCollection<>) || definition == typeof(IEnumerable<>))
                {
                    return Array.CreateInstance(arguments[0], 0);
                }

                if (definition == typeof(IReadOnlyDictionary<,>))
                {
                    return Activator.CreateInstance(typeof(Dictionary<,>).MakeGenericType(arguments));
                }
            }

            return type.IsValueType ? Activator.CreateInstance(type) : null;
        }
    }
}
