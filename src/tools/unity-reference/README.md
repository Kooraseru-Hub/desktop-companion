# Development-only Unity reference

For skeleton-only muscle validation, run from the repository root in Bash:

```bash
python src/tools/unity-reference.py --muscle-reference \
  --editor 'C:/Program Files/Unity/Hub/Editor/6000.6.6f1/Editor/Unity.exe' \
  --model 'C:/path/to/model.vrm'
cargo test --locked --manifest-path src/Cargo.toml -p companion-unity \
  matches_editor_local_rotations_except_body -- --ignored --nocapture
```

This creates an isolated project under `build/reference/unity-oracle` and reports
under `build/reports/unity-humanoid`. It imports only VRM 0 skeleton metadata,
requires an activated Editor, and evaluates neutral, combined and individual
muscle probes. The comparison currently assumes direct humanoid limb links and
default 0.5 twist retention. It excludes hips reconstruction and IK goals.
It fails when the required reference is absent; normal CI leaves it explicitly
unverified. `COMPANION_UNITY_REFERENCE` can select a different exported report.
The report records the actual Editor version. Neither it nor its calibration is
an application runtime dependency or a replacement for native rig binding.

The active route is **LocalPoseReference**, using the original target VRM0 rig and its Avatar settings. Run `../unity-reference.py --editor EDITOR_PATH --local-poses`; this is now the default. It samples PET_IDLE and both PET_WALK clips into a model-bound reference cache, including world-space samples for the native FK checker. `--work-dir` and `--output` allow separate comparison runs under different Editor versions. No imported input scripts are executed.

The earlier normalized VRMA export experiment remains available only through `--legacy-vrma` for diagnosis. It is not the active Mate-Engine playback path. Neither route supplies an end-user Unity importer or embeds Unity in the application. See [the application guide](../../README.md).


This project evaluates reference Humanoid clips in Unity and exports skeletal VRMA data for comparison and native playback. It is not part of the application, an extension runtime, or a promised general Unity-free importer. No Unity DLLs, Editor or Player are linked into or distributed with the companion.

`../unity-reference.py` prepares a disposable copy under root `build/`, then runs an installed, activated Unity Editor. Inputs remain local. It never executes scripts from input animation folders. The target model must be a T-pose humanoid VRM; its original assets are not redistributed. Run the script with `--help` for paths.

UniVRM is pinned to commit `2911cb72a905ab7d8b0f9e03397235d1c0293714` (v0.128.1; emits the stable VRMA 1.0 extension). The two Baxter files are MIT code from [AnimationClipToVrmaSample](https://github.com/malaybaku/AnimationClipToVrmaSample/tree/16393995fee886a8bff3af7128dfa49f3b99eeae), commit `16393995fee886a8bff3af7128dfa49f3b99eeae`; its license is alongside them. No bundled VRoid skeleton or sample model data is copied. The exporter is modified to include the exact final frame instead of truncating clip duration. The wrapper loads the user's own model through UniVRM, builds a skeleton-only Animator, and invokes that exporter. Actual correctness must be checked against sampled motion after Unity runs; source inspection alone is insufficient.

The pinned original example used Unity 2022.3.9f1. Mate records 6000.2.6f2; the skeleton-only probes have been run with installed Editor 6000.6.6f1. These are distinct reference environments, and results must record the actual Editor rather than imply cross-version parity. No input scripts or unrelated projects should be loaded.
