#!/usr/bin/env python3
"""Development-only Unity evaluation; no Unity dependency in the desktop app."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess


def main():
    repo = Path(__file__).resolve().parents[4]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--editor', required=True, type=Path)
    parser.add_argument('--local-poses', action='store_true', default=True)
    parser.add_argument('--legacy-vrma', dest='local_poses', action='store_false')
    parser.add_argument('--batch-vrma', action='store_true',
                        help='Export humanoid clips recursively and report each skipped input')
    parser.add_argument('--work-dir', type=Path)
    parser.add_argument('--model', type=Path, default=repo / 'content/workshop/characters/demo.vrm')
    parser.add_argument('--clips', type=Path, default=repo / 'build/temp/reference/mate-engine')
    parser.add_argument('--output', type=Path, default=repo / 'build/temp/reference/mate-engine/exported')
    args = parser.parse_args()
    if not args.editor.is_file():
        parser.error('Editor executable does not exist; install and activate Unity through Hub')
    clips = sorted(args.clips.rglob('*.anim') if args.batch_vrma else args.clips.glob('*.anim'))
    if not args.model.is_file() or not clips:
        parser.error('model or animation inputs are missing')
    local_poses = args.local_poses and not args.batch_vrma
    project = args.work_dir.resolve() if args.work_dir else repo / 'build/temp/unity-reference'
    shutil.copytree(Path(__file__).with_suffix(''), project, dirs_exist_ok=True)
    shutil.copytree(Path(__file__).resolve().parents[1] / "vendor/AnimationClipToVrma", project / "Assets/Editor/Baxter", dirs_exist_ok=True)
    # Use the already-fetched pinned repository when available, avoiding four
    # independent UPM Git checkouts of the same development dependency.
    univrm = repo / 'build/temp/reference/unity/UniVRM'
    if univrm.is_dir():
        import json
        manifest_path = project / 'Packages/manifest.json'
        manifest = json.loads(manifest_path.read_text())
        folders = {'com.vrmc.gltf': 'UniGLTF',
                   'com.vrmc.univrm': 'VRM', 'com.vrmc.vrm': 'VRM10'}
        for key, folder in folders.items():
            manifest['dependencies'][key] = 'file:' + str(univrm / 'Assets' / folder)
        manifest_path.write_text(json.dumps(manifest, indent=2) + '\n')
    args.output.mkdir(parents=True, exist_ok=True)
    if args.batch_vrma and any(args.output.iterdir()):
        parser.error('use an empty output directory for a batch export')
    env = dict(os.environ, DC_REFERENCE_MODEL=str(args.model.resolve()),
               DC_REFERENCE_CLIPS=str(args.clips.resolve()),
               DC_REFERENCE_OUTPUT=str(args.output.resolve()),
               DC_REFERENCE_BATCH='1' if args.batch_vrma else '0')
    log = project / 'export.log'
    print(f'Unity development reference log: {log}', flush=True)
    result = subprocess.run([str(args.editor.resolve()), '-batchmode', '-nographics',
                             '-projectPath', str(project), '-executeMethod',
                             'DesktopCompanion.LocalPoseReference.Run' if local_poses else 'DesktopCompanion.ReferenceExport.Run', '-logFile', str(log)], env=env)
    editor_log = log.read_text(errors='replace') if log.exists() else ''
    if result.returncode or ('DC_LOCAL_COMPLETE' if local_poses else 'DC_REFERENCE_COMPLETE') not in editor_log:
        raise SystemExit(f'Reference export failed; inspect {log}')
    import hashlib
    import json
    editor_sources = Path(__file__).with_suffix('') / 'Assets/Editor'
    exporter = 'LocalPoseReference.cs' if local_poses else 'ReferenceExport.cs'
    receipt = {
        'purpose': 'Development-only Unity reference; native playback has no Unity runtime',
        'model_sha256': hashlib.sha256(args.model.read_bytes()).hexdigest(),
        'univrm_commit': '2911cb72a905ab7d8b0f9e03397235d1c0293714',
        'exporter_sha256': hashlib.sha256((editor_sources / exporter).read_bytes()).hexdigest(),
        'idle_rates_sha256': hashlib.sha256((Path(__file__).with_suffix('') / 'idle-rates.json').read_bytes()).hexdigest(),
        'legacy_exporter_source_commit': '16393995fee886a8bff3af7128dfa49f3b99eeae',
        'sources': [{'file': p.relative_to(args.clips).as_posix(), 'sha256': hashlib.sha256(p.read_bytes()).hexdigest()}
                    for p in clips],
        'mode': 'original-model-local-poses' if local_poses else ('batch-vrma' if args.batch_vrma else 'legacy-vrma'),
        'skipped': [line.split('DC_REFERENCE_SKIPPED ', 1)[1]
                    for line in editor_log.splitlines() if line.startswith('DC_REFERENCE_SKIPPED ')],
        'editor_version': args.editor.resolve().parents[1].name,
        'outputs': [{'file': p.relative_to(args.output).as_posix(), 'sha256': hashlib.sha256(p.read_bytes()).hexdigest()}
                    for p in ([args.output / 'mate-local-poses.json'] if local_poses else sorted(args.output.rglob('*.vrma')))],
    }
    (args.output / 'provenance.json').write_text(json.dumps(receipt, indent=2) + '\n')
    if args.batch_vrma:
        print(f"Exported {len(receipt['outputs'])} clips, skipped {len(receipt['skipped'])}")
    print(f'Exported reference motions: {args.output}')


if __name__ == '__main__':
    main()
