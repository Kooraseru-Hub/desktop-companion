"""Package the bridge from its declared entry module and local dependencies."""

from pathlib import Path
from xml.sax.saxutils import escape
import argparse
import json
import re
import shutil
import subprocess
import zipfile


def module_files(source: Path, entry: str) -> list[Path]:
    """Follow literal local CommonJS dependencies, rejecting unresolved/escaping paths."""
    source = source.resolve()
    visited: set[Path] = set()
    pending = [source / entry]
    while pending:
        candidate = pending.pop().resolve()
        if not candidate.is_relative_to(source):
            raise ValueError("Bridge module dependency escapes its owning directory")
        if not candidate.is_file():
            raise ValueError(f"Missing bridge module dependency: {candidate}")
        if candidate in visited:
            continue
        visited.add(candidate)
        if candidate.suffix not in (".cjs", ".js"):
            continue
        for reference in re.findall(r"require\(\s*['\"](\.[^'\"]*)['\"]\s*\)", candidate.read_text(encoding="utf-8")):
            dependency = candidate.parent / reference
            if not dependency.is_file() and not dependency.suffix:
                matches = [dependency.with_suffix(suffix) for suffix in (".js", ".json", ".node") if dependency.with_suffix(suffix).is_file()]
                if not matches:
                    raise ValueError(f"Unresolved local dependency: {reference}")
                dependency = matches[0]
            pending.append(dependency)
    return sorted(visited)


def package(source: Path, output: Path) -> Path:
    manifest = json.loads((source / "package.json").read_text(encoding="utf-8"))
    modules = module_files(source, manifest["main"])
    xml = f'''<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011">
<Metadata><Identity Language="en-US" Id="{escape(manifest['name'])}" Version="{escape(manifest['version'])}" Publisher="{escape(manifest['publisher'])}"/>
<DisplayName>{escape(manifest['displayName'])}</DisplayName><Description xml:space="preserve">{escape(manifest['description'])}</Description>
<Tags>local-actions</Tags><Categories>Other</Categories><GalleryFlags>Public</GalleryFlags>
<Properties><Property Id="Microsoft.VisualStudio.Code.Engine" Value="{escape(manifest['engines']['vscode'])}"/></Properties></Metadata>
<Installation><InstallationTarget Id="Microsoft.VisualStudio.Code"/></Installation><Dependencies/>
<Assets><Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true"/></Assets>
</PackageManifest>'''
    output.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(output, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("extension.vsixmanifest", xml)
        archive.writestr("[Content_Types].xml", '''<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="json" ContentType="application/json"/><Default Extension="cjs" ContentType="application/javascript"/><Default Extension="js" ContentType="application/javascript"/><Default Extension="node" ContentType="application/octet-stream"/><Default Extension="vsixmanifest" ContentType="text/xml"/></Types>''')
        archive.write(source / "package.json", "extension/package.json")
        for module in modules:
            archive.write(module, "extension/" + module.relative_to(source.resolve()).as_posix())
    return output


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--package-only", action="store_true")
    options = parser.parse_args()
    source = Path(__file__).resolve().parent
    repository = next(parent for parent in source.parents if (parent / ".git").exists())
    manifest = json.loads((source / "package.json").read_text(encoding="utf-8"))
    output = package(source, repository / "build/temp/tools" / (manifest["name"] + ".vsix"))
    print(output)
    if options.package_only:
        return
    code = shutil.which("code")
    if not code:
        raise SystemExit("VS Code CLI 'code' must be on PATH")
    subprocess.run([code, "--install-extension", str(output), "--force"], check=True)
    installed = subprocess.check_output([code, "--list-extensions"], text=True).splitlines()
    if "kero-tools.local-actions-bridge" in installed:
        subprocess.run([code, "--uninstall-extension", "kero-tools.local-actions-bridge"], check=True)


if __name__ == "__main__":
    main()
