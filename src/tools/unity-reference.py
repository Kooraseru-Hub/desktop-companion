#!/usr/bin/env python3
"""Development-only Unity evaluation; no Unity dependency in the desktop app."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess


def main():
    repo = Path(__file__).resolve().parents[2]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--editor', required=True, type=Path)
    parser.add_argument('--muscle-reference', action='store_true',
                        help='Evaluate skeleton-only HumanPoseHandler probes without importing meshes')
    parser.add_argument('--local-poses', action='store_true', default=True)
    parser.add_argument('--legacy-vrma', dest='local_poses', action='store_false')
    parser.add_argument('--work-dir', type=Path)
    parser.add_argument('--model', type=Path, default=repo / 'mambo.vrm')
    parser.add_argument('--clips', type=Path, default=repo / 'build/reference/mate-engine')
    parser.add_argument('--output', type=Path, default=repo / 'build/reference/mate-engine/exported')
    args = parser.parse_args()
    if not args.editor.is_file():
        parser.error('Editor executable does not exist; install and activate Unity through Hub')
    if args.muscle_reference:
        import json
        import struct
        if not args.model.is_file():
            parser.error('model input is missing')
        with args.model.open('rb') as model:
            header = model.read(20)
            if len(header) != 20 or header[:4] != b'glTF' or header[16:20] != b'JSON':
                parser.error('muscle reference requires a binary glTF model')
            document = json.loads(model.read(struct.unpack_from('<I', header, 12)[0]))
        humanoid = document.get('extensions', {}).get('VRM', {}).get('humanoid')
        if not humanoid:
            parser.error('muscle reference currently supports VRM 0 humanoid mappings only')
        if any('matrix' in node for node in document['nodes']):
            parser.error('matrix nodes need explicit TRS decomposition before reference evaluation')
        project = args.work_dir.resolve() if args.work_dir else repo / 'build/reference/unity-oracle'
        scripts = project / 'Assets/Editor'
        scripts.mkdir(parents=True, exist_ok=True)
        shutil.copy2(Path(__file__).with_suffix('') / 'Assets/Editor/CompanionOracle.cs', scripts)
        packages = project / 'Packages'
        packages.mkdir(exist_ok=True)
        (packages / 'manifest.json').write_text('{"dependencies":{}}\n')
        (project / 'Assets/skeleton.json').write_text(json.dumps({
            'nodes': document['nodes'], 'humanoid': humanoid,
            'roots': document['scenes'][document.get('scene', 0)]['nodes'],
        }))
        output = repo / 'build/reports/unity-humanoid'
        output.mkdir(parents=True, exist_ok=True)
        log = output / 'avatar-editor.log'
        env = dict(os.environ, DC_REFERENCE_OUTPUT=str(output))
        result = subprocess.run([str(args.editor.resolve()), '-batchmode', '-nographics', '-quit',
                                 '-projectPath', str(project), '-executeMethod', 'CompanionOracle.Evaluate',
                                 '-logFile', str(log)], env=env)
        if result.returncode or 'Companion reference Avatar evaluated' not in log.read_text(errors='replace'):
            raise SystemExit(f'Muscle reference failed; inspect {log}')
        print(output / 'avatar-oracle.json')
        return
    if not args.model.is_file() or not list(args.clips.glob('*.anim')):
        parser.error('model or animation inputs are missing')
    project = args.work_dir.resolve() if args.work_dir else repo / 'build/unity-reference'
    shutil.copytree(Path(__file__).with_suffix(''), project, dirs_exist_ok=True)
    # Use the already-fetched pinned repository when available, avoiding four
    # independent UPM Git checkouts of the same development dependency.
    univrm = repo / 'build/reference/unity/UniVRM'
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
    env = dict(os.environ, DC_REFERENCE_MODEL=str(args.model.resolve()),
               DC_REFERENCE_CLIPS=str(args.clips.resolve()),
               DC_REFERENCE_OUTPUT=str(args.output.resolve()))
    log = project / 'export.log'
    print(f'Unity development reference log: {log}', flush=True)
    result = subprocess.run([str(args.editor.resolve()), '-batchmode', '-nographics',
                             '-projectPath', str(project), '-executeMethod',
                             'DesktopCompanion.LocalPoseReference.Run' if args.local_poses else 'DesktopCompanion.ReferenceExport.Run', '-logFile', str(log)], env=env)
    if result.returncode or ('DC_LOCAL_COMPLETE' if args.local_poses else 'DC_REFERENCE_COMPLETE') not in log.read_text(errors='replace'):
        raise SystemExit(f'Reference export failed; inspect {log}')
    import hashlib
    import json
    receipt = {
        'purpose': 'Development-only Unity reference; native playback has no Unity runtime',
        'model_sha256': hashlib.sha256(args.model.read_bytes()).hexdigest(),
        'univrm_commit': '2911cb72a905ab7d8b0f9e03397235d1c0293714',
        'exporter_source_commit': '16393995fee886a8bff3af7128dfa49f3b99eeae',
        'sources': [{'file': p.name, 'sha256': hashlib.sha256(p.read_bytes()).hexdigest()}
                    for p in sorted(args.clips.glob('*.anim'))],
        'mode': 'original-model-local-poses' if args.local_poses else 'legacy-vrma',
        'editor_version': args.editor.resolve().parents[1].name,
        'outputs': [{'file': p.name, 'sha256': hashlib.sha256(p.read_bytes()).hexdigest()}
                    for p in ([args.output / 'mate-local-poses.json'] if args.local_poses else sorted(args.output.glob('*.vrma')))],
    }
    (args.output / 'provenance.json').write_text(json.dumps(receipt, indent=2) + '\n')
    print(f'Exported reference motions: {args.output}')


if __name__ == '__main__':
    main()
