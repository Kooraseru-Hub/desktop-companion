# Development-only Unity reference

The active route is **LocalPoseReference**, using the original target VRM0 rig and its Avatar settings. Run `../unity-reference.py --editor EDITOR_PATH --local-poses`; this is now the default. It samples every `.anim` in `--clips` (including PET_IDLE variants and both PET_WALK clips) into a model-bound reference cache, including world-space samples for the native FK checker. `--work-dir` and `--output` allow separate comparison runs under different Editor versions. No imported input scripts are executed. `idle-rates.json` records the non-unit playback rates from the Mate controller; other clips use their native rate. The native idle pool overlaps poses for three seconds and changes selection every twelve seconds.

The earlier normalized VRMA export experiment remains available only through `--legacy-vrma` for diagnosis. It is not the active Mate-Engine playback path. Neither route supplies an end-user Unity importer or embeds Unity in the application. See [the application guide](../../README.md).


This legacy project exports reference animation data for comparison. It is separate from the live built-in Unity Player plugin described in the [application guide](../../README.md#unitymate-decoder-plugin). The application does not embed Unity DLLs; the optional Player runs in its own process. Editor and Hub remain development dependencies.

`../unity-reference.py` prepares a disposable copy under root `build/`, then runs an installed, activated Unity Editor. Inputs remain local. It never executes scripts from input animation folders. The target model must be a T-pose humanoid VRM; its original assets are not redistributed. Run the script with `--help` for paths.

UniVRM is pinned to commit `2911cb72a905ab7d8b0f9e03397235d1c0293714` (v0.128.1; emits the stable VRMA 1.0 extension). The two Baxter files are MIT code from [AnimationClipToVrmaSample](https://github.com/malaybaku/AnimationClipToVrmaSample/tree/16393995fee886a8bff3af7128dfa49f3b99eeae), commit `16393995fee886a8bff3af7128dfa49f3b99eeae`; its license is alongside them. No bundled VRoid skeleton or sample model data is copied. The exporter is modified to include the exact final frame instead of truncating clip duration. The wrapper loads the user's own model through UniVRM, builds a skeleton-only Animator, and invokes that exporter. Actual correctness must be checked against sampled motion after Unity runs; source inspection alone is insufficient.

The pinned original example used Unity 2022.3.9f1. Mate records 6000.2.6f2; the installed development Editor is 6000.6.6f1. These are distinct reference environments, and results must record the actual Editor rather than imply cross-version parity. No input scripts or unrelated projects should be loaded.
