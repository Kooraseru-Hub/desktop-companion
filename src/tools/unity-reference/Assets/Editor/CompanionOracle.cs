using System;
using System.IO;
using System.Linq;
using System.Collections.Generic;
using System.Reflection;
using UnityEditor;
using UnityEngine;

public static class CompanionOracle
{
    public static void Probe()
    {
        var output = Path.GetFullPath(Path.Combine(Application.dataPath, "../../../reports/unity-humanoid/editor-probe.json"));
        Directory.CreateDirectory(Path.GetDirectoryName(output));
        File.WriteAllText(output, "{\"editor\":\"" + Application.unityVersion + "\",\"muscles\":" + HumanTrait.MuscleCount + ",\"headless\":true}");
        Debug.Log("Companion reference Editor ready: " + Application.unityVersion);
    }

    [Serializable] public class Node { public string name; public float[] translation; public float[] rotation; public float[] scale; public int[] children; }
    [Serializable] public class Bone { public string bone; public int node; public bool useDefaultValues = true; public Vector3 min, max, center; public float axisLength; }
    [Serializable] public class Humanoid { public Bone[] humanBones; public float armStretch, legStretch, upperArmTwist, lowerArmTwist, upperLegTwist, lowerLegTwist, feetSpacing; public bool hasTranslationDoF; }
    [Serializable] public class Skeleton { public Node[] nodes; public Humanoid humanoid; public int[] roots; }
    [Serializable] public class Joint { public string bone; public Vector3 position, worldPosition; public Quaternion rotation, worldRotation; }
    [Serializable] public class Axis { public string muscle; public float minimum, maximum, sign; }
    [Serializable] public class Calibration { public string bone; public Quaternion pre, post; public Axis[] axes; public float hierarchyMass; }
    [Serializable] public class Sample { public string name; public float time; public float[] muscles; public Vector3 bodyPosition; public Quaternion bodyRotation; public Joint[] joints; }
    [Serializable] public class Report { public string editor; public float humanScale; public string[] muscleNames; public Calibration[] calibration; public Joint[] rest; public Sample[] samples; }

    static Joint[] Joints(Animator animator, Bone[] bones)
    {
        return bones.Select(b => {
            var human = (HumanBodyBones)Enum.Parse(typeof(HumanBodyBones), b.bone, true);
            var t = animator.GetBoneTransform(human);
            return new Joint { bone = b.bone, position = t.localPosition, rotation = t.localRotation,
                worldPosition = t.position, worldRotation = t.rotation };
        }).ToArray();
    }

    public static void Evaluate()
    {
        var source = JsonUtility.FromJson<Skeleton>(File.ReadAllText(Path.Combine(Application.dataPath, "skeleton.json")));
        var root = new GameObject("ReferenceRoot");
        var nodes = source.nodes.Select((node, i) => new GameObject(node.name ?? "Node_"+i).transform).ToArray();
        foreach (var t in nodes) t.SetParent(root.transform, false);
        for (int i = 0; i < nodes.Length; ++i) {
            foreach (var child in source.nodes[i].children ?? new int[0]) nodes[child].SetParent(nodes[i], false);
        }
        for (int i = 0; i < nodes.Length; ++i) {
            var node = source.nodes[i];
            nodes[i].localPosition = node.translation == null ? Vector3.zero : new Vector3(node.translation[0], node.translation[1], -node.translation[2]);
            nodes[i].localRotation = node.rotation == null ? Quaternion.identity : new Quaternion(-node.rotation[0], -node.rotation[1], node.rotation[2], node.rotation[3]);
            nodes[i].localScale = node.scale == null ? Vector3.one : new Vector3(node.scale[0], node.scale[1], node.scale[2]);
        }
        var names = HumanTrait.BoneName.ToDictionary(name => name.Replace(" ", ""), name => name, StringComparer.OrdinalIgnoreCase);
        var human = source.humanoid;
        var description = new HumanDescription {
            human = human.humanBones.Select(b => new HumanBone { boneName = nodes[b.node].name, humanName = names[b.bone],
                limit = new HumanLimit { useDefaultValues = b.useDefaultValues, min = b.min, max = b.max, center = b.center, axisLength = b.axisLength } }).ToArray(),
            skeleton = root.GetComponentsInChildren<Transform>().Select(t => new SkeletonBone { name = t.name, position = t.localPosition, rotation = t.localRotation, scale = t.localScale }).ToArray(),
            armStretch = human.armStretch, legStretch = human.legStretch, upperArmTwist = human.upperArmTwist, lowerArmTwist = human.lowerArmTwist,
            upperLegTwist = human.upperLegTwist, lowerLegTwist = human.lowerLegTwist, feetSpacing = human.feetSpacing, hasTranslationDoF = human.hasTranslationDoF
        };
        var avatar = AvatarBuilder.BuildHumanAvatar(root, description);
        if (!avatar.isValid || !avatar.isHuman) throw new Exception("Reference Avatar is not a valid Humanoid");
        var animator = root.AddComponent<Animator>();
        animator.avatar = avatar;
        animator.applyRootMotion = false;
        var rest = Joints(animator, human.humanBones);
        const BindingFlags flags = BindingFlags.Instance | BindingFlags.NonPublic;
        var pre = typeof(Avatar).GetMethod("GetPreRotation", flags);
        var post = typeof(Avatar).GetMethod("GetPostRotation", flags);
        var sign = typeof(Avatar).GetMethod("GetLimitSign", flags);
        if (pre == null || post == null || sign == null) throw new Exception("Editor has no expected Avatar reference-axis accessors");
        var calibration = human.humanBones.Select(b => {
            int id = (int)(HumanBodyBones)Enum.Parse(typeof(HumanBodyBones), b.bone, true);
            var signs = (Vector3)sign.Invoke(avatar, new object[] { id });
            return new Calibration { bone = b.bone, pre = (Quaternion)pre.Invoke(avatar, new object[] { id }), post = (Quaternion)post.Invoke(avatar, new object[] { id }),
                hierarchyMass = HumanTrait.GetBoneDefaultHierarchyMass(id),
                axes = Enumerable.Range(0, 3).Select(axis => { int index = HumanTrait.MuscleFromBone(id, axis); return index < 0 ? null : new Axis {
                    muscle = HumanTrait.MuscleName[index], minimum = HumanTrait.GetMuscleDefaultMin(index), maximum = HumanTrait.GetMuscleDefaultMax(index), sign = signs[axis] }; }).ToArray() };
        }).ToArray();
        var samples = new List<Sample>();
        using (var handler = new HumanPoseHandler(avatar, root.transform)) {
            var tpose = new HumanPose();
            handler.GetHumanPose(ref tpose);
            samples.Add(new Sample { name = "source_tpose", muscles = (float[])tpose.muscles.Clone(), bodyPosition = tpose.bodyPosition,
                bodyRotation = tpose.bodyRotation, joints = Joints(animator, human.humanBones) });
            foreach (var setting in new[] { 0f, -0.5f, 0.5f }) {
                var muscles = new float[HumanTrait.MuscleCount];
                if (setting != 0) for (int i = 0; i < muscles.Length; ++i) muscles[i] = setting;
                var pose = new HumanPose { bodyPosition = new Vector3(0, 1, 0), bodyRotation = Quaternion.identity, muscles = muscles };
                handler.SetHumanPose(ref pose);
                samples.Add(new Sample { name = "muscle_probe", time = setting, muscles = (float[])muscles.Clone(), bodyPosition = pose.bodyPosition, bodyRotation = pose.bodyRotation, joints = Joints(animator, human.humanBones) });
            }
            for (int index = 0; index < HumanTrait.MuscleCount; ++index) {
                var muscles = new float[HumanTrait.MuscleCount]; muscles[index] = 0.5f;
                var pose = new HumanPose { bodyPosition = new Vector3(0, 1, 0), bodyRotation = Quaternion.identity, muscles = muscles };
                handler.SetHumanPose(ref pose);
                samples.Add(new Sample { name = "isolated:"+HumanTrait.MuscleName[index], time = 0.5f, muscles = muscles,
                    bodyPosition = pose.bodyPosition, bodyRotation = pose.bodyRotation, joints = Joints(animator, human.humanBones) });
            }
        }
        var directory = Environment.GetEnvironmentVariable("DC_REFERENCE_OUTPUT") ?? Path.GetFullPath(Path.Combine(Application.dataPath, "../../../reports/unity-humanoid"));
        Directory.CreateDirectory(directory);
        var output = Path.Combine(directory, "avatar-oracle.json");
        File.WriteAllText(output, JsonUtility.ToJson(new Report { editor = Application.unityVersion, humanScale = animator.humanScale,
            muscleNames = HumanTrait.MuscleName, calibration = calibration, rest = rest, samples = samples.ToArray() }, true));
        Debug.Log("Companion reference Avatar evaluated with " + calibration.Length + " bones");
        UnityEngine.Object.DestroyImmediate(root);
        UnityEngine.Object.DestroyImmediate(avatar);
    }
}
