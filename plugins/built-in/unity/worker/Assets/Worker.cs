using System;
using System.IO;
using System.Linq;
using System.Threading;
using System.Collections.Concurrent;
using System.Net.Sockets;
using UnityEngine;
using UnityEngine.Animations;
using UnityEngine.Playables;

// Built-in evaluator only. No input scripts, scene loading, or plugin discovery.
public sealed class Worker : MonoBehaviour
{
    [Serializable] public class Node { public int parent; public float[] translation, rotation, scale; }
    [Serializable] public class Bone { public string bone; public int node; }
    [Serializable] public class Rig { public Node[] nodes; public Bone[] bones; public float[] twist; }
    [Serializable] public class Request { public string op; public Rig rig; public float idle_time, walk_time, blend, direction; public bool foot_ik; }
    [Serializable] public class Joint { public string bone; public float[] position, rotation; }
    [Serializable] public class Reply { public string error, token; public Joint[] joints; public float walk_duration; }
    readonly BlockingCollection<string> incoming = new BlockingCollection<string>(4);
    Stream output;
    TcpClient connection;
    GameObject skeleton;
    Avatar avatar;
    Animator animator;
    Transform[] nodes;
    Bone[] bones;
    PlayableGraph graph;
    AnimationMixerPlayable mixer;
    AnimationClipPlayable[] clips;
    float walkDuration;

    [RuntimeInitializeOnLoadMethod(RuntimeInitializeLoadType.AfterSceneLoad)]
    static void Boot() { new GameObject("AnimationWorker").AddComponent<Worker>(); }

    void Awake()
    {
        if (Application.isEditor) return;
        Application.runInBackground = true;
        Application.targetFrameRate = -1;
        QualitySettings.vSyncCount = 0;
        var arguments = Environment.GetCommandLineArgs();
        var index = Array.IndexOf(arguments, "--ipc");
        if (index < 0 || index + 2 >= arguments.Length) { Application.Quit(2); return; }
        connection = new TcpClient();
        connection.Connect("127.0.0.1", int.Parse(arguments[index + 1]));
        output = connection.GetStream();
        Write(new Reply { token = arguments[index + 2] });
        new Thread(Read) { IsBackground = true }.Start();
    }

    void Read()
    {
        try {
            using (var stream = output) {
                var bytes = new System.Collections.Generic.List<byte>();
                int value;
                while ((value = stream.ReadByte()) >= 0) {
                    if (value == 10) { incoming.Add(System.Text.Encoding.UTF8.GetString(bytes.ToArray())); bytes.Clear(); }
                    else { if (bytes.Count >= 4 * 1024 * 1024) throw new Exception("Request exceeds byte budget"); bytes.Add((byte)value); }
                }
            }
        } catch { }
        incoming.CompleteAdding();
    }

    void Update()
    {
        if (!incoming.TryTake(out var line)) { if (incoming.IsCompleted) Application.Quit(); return; }
        try {
            var request = JsonUtility.FromJson<Request>(line);
            if (request.op == "bind") Bind(request.rig);
            else if (request.op == "sample") Sample(request);
            else throw new Exception("Unknown worker operation");
            Write(new Reply { joints = Joints(), walk_duration = walkDuration });
        } catch (Exception error) { Write(new Reply { error = error.Message }); }
    }

    void Write(Reply reply)
    {
        var bytes = System.Text.Encoding.UTF8.GetBytes("DCPOSE " + JsonUtility.ToJson(reply) + "\n");
        output.Write(bytes, 0, bytes.Length);
        output.Flush();
    }

    static Vector3 V(float[] v) { return new Vector3(v[0], v[1], -v[2]); }
    static Quaternion Q(float[] q) { return new Quaternion(-q[0], -q[1], q[2], q[3]); }

    static string HumanName(string bone)
    {
        switch (bone) {
            case "leftThumbMetacarpal": bone = "leftThumbProximal"; break;
            case "leftThumbProximal": bone = "leftThumbIntermediate"; break;
            case "rightThumbMetacarpal": bone = "rightThumbProximal"; break;
            case "rightThumbProximal": bone = "rightThumbIntermediate"; break;
        }
        return HumanTrait.BoneName[(int)Enum.Parse(typeof(HumanBodyBones), bone, true)];
    }

    public void Bind(Rig rig)
    {
        if (skeleton != null) throw new Exception("Worker already bound");
        if (rig == null || rig.nodes == null || rig.nodes.Length == 0 || rig.nodes.Length > 4096 || rig.bones.Length > 55)
            throw new Exception("Invalid rig bounds");
        skeleton = new GameObject("Rig");
        nodes = rig.nodes.Select((n, i) => new GameObject("Node_" + i).transform).ToArray();
        for (int i = 0; i < nodes.Length; ++i) {
            var n = rig.nodes[i];
            nodes[i].SetParent(n.parent < 0 ? skeleton.transform : nodes[n.parent], false);
            nodes[i].localPosition = V(n.translation);
            nodes[i].localRotation = Q(n.rotation);
            nodes[i].localScale = new Vector3(n.scale[0], n.scale[1], n.scale[2]);
        }
        bones = rig.bones;
        var human = new HumanDescription {
            human = bones.Select(b => new HumanBone { boneName = nodes[b.node].name,
                humanName = HumanName(b.bone),
                limit = new HumanLimit { useDefaultValues = true } }).ToArray(),
            skeleton = skeleton.GetComponentsInChildren<Transform>().Select(t => new SkeletonBone {
                name = t.name, position = t.localPosition, rotation = t.localRotation, scale = t.localScale }).ToArray(),
            upperArmTwist = rig.twist[0], lowerArmTwist = rig.twist[1], upperLegTwist = rig.twist[2], lowerLegTwist = rig.twist[3],
            armStretch = 0.05f, legStretch = 0.05f,
        };
        avatar = AvatarBuilder.BuildHumanAvatar(skeleton, human);
        if (!avatar.isValid || !avatar.isHuman) throw new Exception("Unity rejected Humanoid avatar");
        animator = skeleton.AddComponent<Animator>();
        animator.avatar = avatar;
        animator.cullingMode = AnimatorCullingMode.AlwaysAnimate;
        animator.applyRootMotion = false;
        graph = PlayableGraph.Create("LiveAnimation");
        graph.SetTimeUpdateMode(DirectorUpdateMode.Manual);
        mixer = AnimationMixerPlayable.Create(graph, 3);
        clips = new AnimationClipPlayable[3];
        var names = new[] { "PET_IDLE", "PET_WALK_LEFT", "PET_WALK_RIGHT" };
        for (int i = 0; i < names.Length; ++i) {
            var clip = Resources.Load<AnimationClip>(names[i]);
            if (clip == null || !clip.humanMotion) throw new Exception("Missing Humanoid clip: " + names[i]);
            if (i == 1) walkDuration = clip.length;
            clips[i] = AnimationClipPlayable.Create(graph, clip);
            graph.Connect(clips[i], 0, mixer, i);
        }
        var target = AnimationPlayableOutput.Create(graph, "Pose", animator);
        target.SetSourcePlayable(mixer);
        graph.Play();
    }

    public void Sample(Request request)
    {
        if (clips == null) throw new Exception("Bind required");
        for (int i = 0; i < clips.Length; ++i) {
            // PET_IDLE is played at 0.4 in Mate's V2 controller blend tree.
            // Assets/MATE ENGINE - Animations/AvatarAnimatorControllerV2.controller
            clips[i].SetTime(i == 0 ? request.idle_time * 0.4 : request.walk_time);
            clips[i].SetApplyFootIK(request.foot_ik);
            clips[i].SetApplyPlayableIK(false);
            mixer.SetInputWeight(i, i == 0 ? 1 - request.blend : ((request.direction < 0 ? 1 : 2) == i ? request.blend : 0));
        }
        graph.Evaluate(0);
    }

    public Joint[] Joints() { return bones.Select(b => {
        var t = nodes[b.node]; var p = t.localPosition; var q = t.localRotation;
        return new Joint { bone = b.bone, position = new[] { p.x, p.y, -p.z }, rotation = new[] { -q.x, -q.y, q.z, q.w } };
    }).ToArray(); }

    void OnDestroy() { if (graph.IsValid()) graph.Destroy(); if (avatar != null) Destroy(avatar); connection?.Close(); }
}
