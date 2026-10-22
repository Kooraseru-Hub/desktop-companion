#!/usr/bin/env python3
"""Stage only build-declared factory resources; never discover user content."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import tempfile
import tomllib


def stage(root: Path, destination: Path) -> None:
    declaration = tomllib.loads((root / 'source/build.toml').read_text())['resources']
    resources = {}
    payloads = {}
    for relative in declaration['files']:
        # Manifest identities must remain portable relative paths. Do not let
        # lexical parent traversal survive even when its resolved file is legal.
        parts = relative.split('/')
        if len(parts) < 2 or parts[0] != 'assets' or any(part in ('', '.', '..') for part in parts) or '\\' in relative:
            raise ValueError(f'Invalid resource identity: {relative}')
        source = root / relative
        resolved = source.resolve(strict=True)
        if not resolved.is_relative_to((root / 'assets').resolve()) or not resolved.is_file():
            raise ValueError(f'Resource must be a regular file under assets/: {relative}')
        target = Path(relative).relative_to('assets').as_posix()
        if target in resources:
            raise ValueError(f'Duplicate resource: {target}')
        content = resolved.read_bytes()
        payloads[target] = content
        resources[target] = {'sha256': hashlib.sha256(content).hexdigest()}
    defaults = {}
    for category, relative in declaration.get('defaults', {}).items():
        target = Path(relative).relative_to('assets').as_posix()
        if target not in resources:
            raise ValueError(f'Default {category} is not in resources.files: {relative}')
        defaults[category] = target
    destination.parent.mkdir(parents=True, exist_ok=True)
    # Validate and assemble before touching the previous staged resources. This
    # output contains packaged baselines only; it must never be a Workshop root.
    with tempfile.TemporaryDirectory(prefix='resources-', dir=destination.parent) as temporary:
        prepared = Path(temporary) / 'prepared'
        prepared.mkdir()
        for relative, content in payloads.items():
            output = prepared / relative
            output.parent.mkdir(parents=True, exist_ok=True)
            output.write_bytes(content)
        (prepared / 'manifest.json').write_text(json.dumps({'defaults': defaults, 'files': resources}, indent=2) + '\n')
        previous = Path(temporary) / 'previous'
        if destination.exists():
            os.replace(destination, previous)
        try:
            os.replace(prepared, destination)
        except BaseException:
            if previous.exists():
                os.replace(previous, destination)
            raise


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--destination', required=True, type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[2]
    stage(root, args.destination.resolve())


if __name__ == '__main__':
    main()
