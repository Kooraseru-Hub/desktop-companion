"""Build the optional built-in Unity Player; all generated output stays in build/."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import urllib.request
import urllib.parse
import platform
import struct

root = Path(__file__).resolve().parents[4]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--editor', required=True, type=Path)
parser.add_argument('--mate', type=Path, default=root.parent / 'Mate-Engine')
parser.add_argument('--arch', choices=['arm64', 'x64'], default='arm64' if platform.machine().lower() in ('arm64', 'aarch64') else 'x64')
args = parser.parse_args()
project = root / 'build/temp/reference/unity-worker'
shutil.copytree(root / 'plugins/built-in/unity/worker', project, dirs_exist_ok=True)
(project / 'Packages').mkdir(exist_ok=True)
(project / 'Packages/manifest.json').write_text('{"dependencies":{"com.unity.modules.animation":"1.0.0","com.unity.modules.jsonserialize":"1.0.0"}}\n')
resources = project / 'Assets/Resources'
resources.mkdir(exist_ok=True)
# Import originals at build time. No generated pose tables, no model bundled.
revision = '2c5ea6b8f4cf5e1773a0816b46d9267cda5174d4'
for name, folder in [('PET_IDLE', 'PET_IDLE'), ('PET_WALK_LEFT', 'PET_LOCOMOTION'), ('PET_WALK_RIGHT', 'PET_LOCOMOTION')]:
    path = 'Assets/MATE ENGINE - Animations/' + folder + '/' + name + '.anim'
    entry = subprocess.check_output(['git', '-C', str(args.mate), 'ls-tree', revision, '--', path]).decode().strip()
    if not entry:
        raise SystemExit('Missing pinned animation: ' + path)
    blob = entry.split()[2]
    local = subprocess.run(['git', '-C', str(args.mate), 'cat-file', 'blob', blob], capture_output=True)
    if local.returncode:
        url = 'https://raw.githubusercontent.com/shinyflvre/Mate-Engine/' + revision + '/' + urllib.parse.quote(path)
        with urllib.request.urlopen(url, timeout=60) as response:
            content = response.read(16 * 1024 * 1024 + 1)
        import hashlib
        actual = hashlib.sha1(b'blob ' + str(len(content)).encode() + b'\0' + content).hexdigest()
        if actual != blob:
            raise SystemExit('Downloaded original differs from pinned Git object: ' + path)
    else:
        content = local.stdout
    (resources / (name + '.anim')).write_bytes(content)
output = root / 'build/temp/plugins/unity'
output.mkdir(parents=True, exist_ok=True)
marker = output / 'build-complete.txt'
if marker.exists():
    marker.unlink()
log = root / 'build/debug/reports/unity-worker-build.log'
log.parent.mkdir(exist_ok=True)
result = subprocess.run([str(args.editor), '-batchmode', '-nographics', '-quit',
                         '-projectPath', str(project), '-executeMethod', 'BuildWorker.Build', '-logFile', str(log)],
                        env=dict(os.environ, DC_WORKER_OUTPUT=str(output / 'companion-unity.exe'), DC_WORKER_ARCH=args.arch))
if result.returncode or not marker.is_file():
    raise SystemExit('Worker build failed; inspect ' + str(log))
data = (output / 'companion-unity.exe').read_bytes()
machine = struct.unpack_from('<H', data, struct.unpack_from('<I', data, 0x3c)[0] + 4)[0]
if machine != (0xaa64 if args.arch == 'arm64' else 0x8664):
    marker.unlink()
    raise SystemExit('Player architecture does not match requested target')
print(output / 'companion-unity.exe')
