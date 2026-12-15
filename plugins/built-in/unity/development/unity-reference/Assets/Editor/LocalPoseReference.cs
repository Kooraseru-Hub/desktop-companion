// Development reference: sample the original VRM0 rig, without normalized VRMA retargeting.
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using UnityEditor;
using UnityEngine;
using UniGLTF;
using UniVRM10;
using VRM;

namespace DesktopCompanion
{
    public static class LocalPoseReference
    {
        [Serializable] public class V3 { public float x, y, z; public V3(Vector3 v) { x=v.x; y=v.y; z=-v.z; } }
        [Serializable] public class Q4 { public float x, y, z, w; public Q4(Quaternion q) { x=-q.x; y=-q.y; z=q.z; w=q.w; } }
        [Serializable] public class Joint { public string bone; public V3 position; public Q4 rotation; }
        [Serializable] public class Frame { public float time; public Joint[] joints; public V3[] world_positions; }
        [Serializable] public class Motion { public string name; public float rate=1; public float duration; public Frame[] frames; }
        [Serializable] public class Bundle { public int version=1; public string model_sha256; public Joint[] rest; public Motion[] motions; }
        [Serializable] public class Rate { public string name; public float rate; }
        [Serializable] public class Rates { public Rate[] motions; }
        static string BoneName(HumanBodyBones bone)
        {
            var name=Vrm10HumanoidBoneSpecification.ConvertFromUnityBone(bone).ToString();
            return char.ToLowerInvariant(name[0])+name.Substring(1);
        }
        static Joint Read(HumanBodyBones bone, Transform transform) => new Joint {
            bone=BoneName(bone), position=new V3(transform.localPosition), rotation=new Q4(transform.localRotation)
        };
        public static async void Run()
        {
            RuntimeGltfInstance instance=null;
            try
            {
                var model=Environment.GetEnvironmentVariable("DC_REFERENCE_MODEL");
                var inputs=Environment.GetEnvironmentVariable("DC_REFERENCE_CLIPS");
                var output=Environment.GetEnvironmentVariable("DC_REFERENCE_OUTPUT");
                instance=await VrmUtility.LoadAsync(model, new ImmediateCaller());
                var animator=instance.GetComponent<Animator>();
                if (animator==null || !animator.isHuman) throw new Exception("Original VRM0 rig has no Humanoid Animator");
                var bones=Enum.GetValues(typeof(HumanBodyBones)).Cast<HumanBodyBones>()
                    .Where(b=>b!=HumanBodyBones.LastBone && animator.GetBoneTransform(b)!=null).ToArray();
                var transforms=bones.Select(animator.GetBoneTransform).ToArray();
                var rest=bones.Select((b,i)=>Read(b,transforms[i])).ToArray();
                var originalPositions=transforms.Select(t=>t.localPosition).ToArray();
                var originalRotations=transforms.Select(t=>t.localRotation).ToArray();
                var rates=JsonUtility.FromJson<Rates>(File.ReadAllText("idle-rates.json")).motions;
                var motions=new List<Motion>();
                foreach(var name in Directory.GetFiles(inputs,"*.anim").Select(Path.GetFileNameWithoutExtension).OrderBy(n=>n,StringComparer.Ordinal))
                {
                    Directory.CreateDirectory("Assets/ReferenceInputs");
                    var path="Assets/ReferenceInputs/"+name+".anim";
                    File.Copy(Path.Combine(inputs,name+".anim"),path,true);
                    AssetDatabase.ImportAsset(path,ImportAssetOptions.ForceSynchronousImport);
                    var clip=AssetDatabase.LoadAssetAtPath<AnimationClip>(path);
                    var frames=new List<Frame>();
                    var count=Mathf.CeilToInt(clip.length*60);
                    for(var frame=0;frame<=count;frame++)
                    {
                        for(var i=0;i<transforms.Length;i++) {
                            transforms[i].localPosition=originalPositions[i]; transforms[i].localRotation=originalRotations[i];
                        }
                        var time=frame==count ? clip.length : frame/60f;
                        if(frame<count && time>=clip.length) continue;
                        clip.SampleAnimation(animator.gameObject,time);
                        frames.Add(new Frame {time=time,
                            joints=bones.Select((b,i)=>Read(b,transforms[i])).ToArray(),
                            world_positions=transforms.Select(t=>new V3(t.position)).ToArray()});
                    }
                    motions.Add(new Motion {name=name,rate=rates.FirstOrDefault(r=>r.name==name)?.rate ?? 1f,duration=clip.length,frames=frames.ToArray()});
                    Debug.Log("DC_LOCAL_POSE "+name+" frames="+frames.Count);
                }
                using(var sha=System.Security.Cryptography.SHA256.Create()) {
                    var hash=BitConverter.ToString(sha.ComputeHash(File.ReadAllBytes(model))).Replace("-","").ToLowerInvariant();
                    var bundle=new Bundle {model_sha256=hash,rest=rest,motions=motions.ToArray()};
                    Directory.CreateDirectory(output);
                    File.WriteAllText(Path.Combine(output,"mate-local-poses.json"),JsonUtility.ToJson(bundle));
                }
                Debug.Log("DC_LOCAL_COMPLETE");
                EditorApplication.Exit(0);
            }
            catch(Exception exception) {Debug.LogException(exception);EditorApplication.Exit(1);}
            finally {if(instance!=null) UnityEngine.Object.DestroyImmediate(instance.gameObject);}
        }
    }
}
