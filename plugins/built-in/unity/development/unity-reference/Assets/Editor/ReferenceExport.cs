// Development-only reference export. Never shipped in the desktop application.
using System;
using System.IO;
using Baxter;
using UnityEditor;
using UnityEngine;
using UniVRM10;

namespace DesktopCompanion
{
    public static class ReferenceExport
    {
        public static async void Run()
        {
            GameObject reference = null;
            Vrm10Instance model = null;
            try
            {
                var modelPath = Environment.GetEnvironmentVariable("DC_REFERENCE_MODEL");
                var clipsPath = Environment.GetEnvironmentVariable("DC_REFERENCE_CLIPS");
                var outputPath = Environment.GetEnvironmentVariable("DC_REFERENCE_OUTPUT");
                if (string.IsNullOrEmpty(modelPath) || string.IsNullOrEmpty(clipsPath)
                    || string.IsNullOrEmpty(outputPath))
                    throw new ArgumentException("DC_REFERENCE_MODEL, DC_REFERENCE_CLIPS and DC_REFERENCE_OUTPUT are required");
                Directory.CreateDirectory(outputPath);
                model = await Vrm10.LoadPathAsync(modelPath, canLoadVrm0X: true,
                    controlRigGenerationOption: ControlRigGenerationOption.None, showMeshes: false);
                if (model == null) throw new InvalidOperationException("VRM import returned no model");
                var source = model.GetComponent<Animator>();
                if (source == null || !source.isHuman)
                    throw new InvalidOperationException("Reference model has no valid Humanoid Animator");
                var batch = Environment.GetEnvironmentVariable("DC_REFERENCE_BATCH") == "1";
                var scope = batch ? SearchOption.AllDirectories : SearchOption.TopDirectoryOnly;
                var exported = 0;
                var skipped = 0;
                foreach (var assetPath in Directory.GetFiles(clipsPath, "*.anim", scope))
                {
                    var input = Path.GetRelativePath(clipsPath, assetPath);
                    try
                    {
                        var relative = Path.Combine("Assets/ReferenceInputs", input).Replace('\\', '/');
                        Directory.CreateDirectory(Path.GetDirectoryName(relative));
                        File.Copy(assetPath, relative, true);
                        AssetDatabase.ImportAsset(relative, ImportAssetOptions.ForceSynchronousImport);
                        var clip = AssetDatabase.LoadAssetAtPath<AnimationClip>(relative);
                        if (clip == null || !clip.isHumanMotion)
                            throw new InvalidOperationException("Not a humanoid clip");
                        var animator = HumanoidBuilder.CreateHumanoid(source);
                        reference = animator.gameObject;
                        if (!animator.avatar.isValid || !animator.avatar.isHuman)
                            throw new InvalidOperationException("Reference skeleton could not build a valid Avatar");
                        var bytes = AnimationClipToVrmaCore.Create(animator, clip);
                        var output = Path.Combine(outputPath, Path.ChangeExtension(input, ".vrma"));
                        Directory.CreateDirectory(Path.GetDirectoryName(output));
                        File.WriteAllBytes(output + ".tmp", bytes);
                        if (File.Exists(output)) File.Delete(output);
                        File.Move(output + ".tmp", output);
                        exported++;
                        Debug.Log("DC_REFERENCE_EXPORTED " + input + " duration=" + clip.length);
                    }
                    catch (Exception exception) when (batch)
                    {
                        skipped++;
                        Debug.LogWarning("DC_REFERENCE_SKIPPED " + input + ": " + exception.Message);
                    }
                    finally
                    {
                        if (reference != null)
                            UnityEngine.Object.DestroyImmediate(reference);
                        reference = null;
                    }
                }
                Debug.Log($"DC_REFERENCE_SUMMARY exported={exported} skipped={skipped}");
                if (exported == 0)
                    throw new InvalidOperationException("No humanoid clips were exported");
                Debug.Log("DC_REFERENCE_COMPLETE");
                EditorApplication.Exit(0);
            }
            catch (Exception exception)
            {
                Debug.LogException(exception);
                EditorApplication.Exit(1);
            }
            finally
            {
                if (reference != null) UnityEngine.Object.DestroyImmediate(reference);
                if (model != null) UnityEngine.Object.DestroyImmediate(model.gameObject);
            }
        }
    }
}
