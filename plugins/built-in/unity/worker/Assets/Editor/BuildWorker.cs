using System;
using System.IO;
using UnityEditor;
using UnityEditor.Build;
using UnityEditor.Build.Reporting;
using UnityEditor.SceneManagement;

public static class BuildWorker
{
    [Serializable] public class Cases { public Worker.Request[] cases; }
    [Serializable] public class Poses { public Worker.Reply[] poses; }

    // Development reference only: evaluate the same requests in the Editor.
    public static void Reference()
    {
        var rig = UnityEngine.JsonUtility.FromJson<Worker.Rig>(File.ReadAllText(Environment.GetEnvironmentVariable("DC_WORKER_RIG")));
        var cases = UnityEngine.JsonUtility.FromJson<Cases>(File.ReadAllText(Environment.GetEnvironmentVariable("DC_WORKER_REQUESTS")));
        var obj = new UnityEngine.GameObject("EditorReference");
        var worker = obj.AddComponent<Worker>();
        worker.Bind(rig);
        var poses = new System.Collections.Generic.List<Worker.Reply>();
        foreach (var request in cases.cases) {
            worker.Sample(request);
            poses.Add(new Worker.Reply { joints = worker.Joints() });
        }
        File.WriteAllText(Environment.GetEnvironmentVariable("DC_WORKER_REFERENCE"), UnityEngine.JsonUtility.ToJson(new Poses { poses = poses.ToArray() }));
        UnityEngine.Object.DestroyImmediate(obj);
    }

    public static void Build()
    {
        var output = Environment.GetEnvironmentVariable("DC_WORKER_OUTPUT");
        var arch = Environment.GetEnvironmentVariable("DC_WORKER_ARCH") ?? "arm64";
        PlayerSettings.SetScriptingBackend(NamedBuildTarget.Standalone, ScriptingImplementation.Mono2x);
        PlayerSettings.runInBackground = true;
        PlayerSettings.fullScreenMode = UnityEngine.FullScreenMode.Windowed;
        // Same setting used by Unity's desktop build UI:
        // https://github.com/Unity-Technologies/UnityCsReference/blob/master/Editor/Mono/BuildPipeline/DesktopStandaloneBuildWindowExtension.cs
        EditorUserBuildSettings.selectedStandaloneTarget = BuildTarget.StandaloneWindows64;
        EditorUserBuildSettings.SetPlatformSettings(BuildPipeline.GetBuildTargetName(BuildTarget.StandaloneWindows64), "Architecture", arch == "arm64" ? "ARM64" : "x64");
        EditorSceneManager.NewScene(NewSceneSetup.EmptyScene, NewSceneMode.Single);
        EditorSceneManager.SaveScene(EditorSceneManager.GetActiveScene(), "Assets/Worker.unity");
        var report = BuildPipeline.BuildPlayer(new BuildPlayerOptions {
            scenes = new[] { "Assets/Worker.unity" }, locationPathName = output,
            target = BuildTarget.StandaloneWindows64, options = BuildOptions.None });
        if (report.summary.result != BuildResult.Succeeded) throw new Exception("Worker Player build failed");
        File.WriteAllText(Path.Combine(Path.GetDirectoryName(output), "build-complete.txt"), report.summary.result.ToString());
    }
}
