#!/usr/bin/env python3
"""One-time migration to current Template with the companion application preserved."""
import pathlib, shutil, json, re, tomllib, subprocess
root=pathlib.Path.cwd()
up=root/"build/template-upstream"
def copy(path):
    src,dst=up/path,root/path
    if dst.exists():
        shutil.rmtree(dst) if dst.is_dir() else dst.unlink()
    dst.parent.mkdir(parents=True,exist_ok=True)
    shutil.copytree(src,dst) if src.is_dir() else shutil.copy2(src,dst)
def edit(path,func):
    f=root/path
    val=func(f.read_text())
    assert val,path
    f.write_text(val)
for path in ["ci","rules","config/luau","config/docker",".github/actions"]:
    copy(path)
for path in [".kero",".luau-lsp",".cargo",".vscode","fabricator","libraries","publication","security","validation",".github/integration","config/tools",".actrc",".luaurc",".stylua.toml",".styluaignore"]:
    f=root/path
    if f.exists():
        shutil.rmtree(f) if f.is_dir() else f.unlink()
edit("config/project.toml",lambda x:x.replace('include = ["src", ".cargo"]','include = ["src"]').replace("publication/releases/versions.toml","ci/publication/releases/versions.toml"))
cargo=root/"src/cargo"
cargo.mkdir(parents=True,exist_ok=True)
old=root/"src/Cargo.toml"
assert old.is_file() and (root/"src/Cargo.lock").is_file()
manifest=old.read_text()
old.unlink()
shutil.move(root/"src/Cargo.lock",cargo/"Cargo.lock")
(cargo/"config.toml").write_text('[build]\ntarget-dir = "build/target"\n')
for a,b in [
    ('"platform/windows-host", "platform/wayland-gpu", "api/plugin", "plugins/builtin/unity"','"../platform/windows-host", "../platform/wayland-gpu", "../api/plugin", "../plugins/builtin/unity"'),
    ('exclude = ["vendor/bevy_vrm"]','exclude = ["../vendor/bevy_vrm"]'),
    ('path = "app/main.rs"','path = "../app/main.rs"'),
    ('path = "tools/generate_idle.rs"','path = "../tools/generate_idle.rs"'),
    ('path = "api/plugin"','path = "../api/plugin"'),
    ('path = "plugins/builtin/unity"','path = "../plugins/builtin/unity"'),
    ('path = "platform/wayland-gpu"','path = "../platform/wayland-gpu"'),
    ('path = "platform/windows-host"','path = "../platform/windows-host"'),
    ('path = "vendor/bevy_vrm"','path = "../vendor/bevy_vrm"')
]:
    assert a in manifest,a
    manifest=manifest.replace(a,b)
(cargo/"Cargo.toml").write_text(manifest)
for path,relative in [
    ("src/api/plugin/Cargo.toml","../../cargo"),
    ("src/platform/wayland-gpu/Cargo.toml","../../cargo"),
    ("src/platform/windows-host/Cargo.toml","../../cargo"),
    ("src/plugins/builtin/unity/Cargo.toml","../../../cargo")
]:
    edit(path,lambda x,v=relative:x.replace("[package]\n",'[package]\nworkspace = "'+v+'"\n',1))
edit("src/tools/generate_idle.rs",lambda x:x.replace('PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets")','PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../assets")'))
def win(s):
    s=s.replace("--manifest-path src/Cargo.toml","--manifest-path src/cargo/Cargo.toml")
    for op in ["build","fmt","test","clippy"]:
        s=s.replace('"$cargo_command" '+op+' ','"$cargo_command" --config src/cargo/config.toml '+op+' ')
    return s
edit("src/tools/windows.sh",win)
edit("src/tools/dev.sh",lambda x:x.replace('(cd -- "$source_dir" && cargo build --locked --bin desktop-companion -j 4)','(cd -- "$project_dir" && CARGO_TARGET_DIR="$project_dir/build/target" cargo --config src/cargo/config.toml build --locked --manifest-path src/cargo/Cargo.toml --bin desktop-companion -j 4)'))
def docker(s):
    for op in ["fmt","test","clippy","build"]:
        s=s.replace("cargo "+op+" ","cargo --config src/cargo/config.toml "+op+" ")
    return s.replace("--manifest-path src/Cargo.toml","--manifest-path src/cargo/Cargo.toml")
edit("src/ci/Dockerfile",docker)
build_sh="""#!/usr/bin/env bash
set -euo pipefail
repo_root=$(cd -- "$(dirname -- "$0")/../.." && pwd -P)
cd -- "$repo_root"
case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*)
        bash src/tools/windows.sh test
        cargo_bin=$(command -v cargo.exe || command -v cargo)
        if [[ -n "$USERPROFILE" ]]; then
            preferred="$(cygpath -u "$USERPROFILE")/.cargo/bin/cargo.exe"
            [[ ! -x "$preferred" ]] || cargo_bin="$preferred"
        fi
        export CARGO_TARGET_DIR="$(cygpath -am "$repo_root/build/target")"
        export CARGO_BUILD_JOBS=2
        "$cargo_bin" --config src/cargo/config.toml build --locked --manifest-path src/cargo/Cargo.toml --release --bin desktop-companion
        executable="$repo_root/build/target/release/desktop-companion.exe"
        "$executable" --windows-host-check
        mkdir -p build/distribution/bin
        cp "$executable" build/distribution/bin/desktop-companion.exe
        ;;
    *)
        [[ "$(docker info --format '{{.OSType}}')" == linux ]] || {
            echo 'Application CI requires Docker with Linux containers.' >&2
            exit 1
        }
        docker build --progress=plain --file src/ci/Dockerfile --output type=local,dest=build/distribution src
        ;;
esac
"""
(root/"src/ci/build.sh").write_text(build_sh)
(root/"src/ci/build.sh").chmod(0o755)
(root/"src/ci/windows.ps1").unlink()
settings_path=root/"config/luau/luau-lsp/settings.json"
settings=json.loads(settings_path.read_text())
settings["rust-analyzer.linkedProjects"]=["src/cargo/Cargo.toml"]
settings["rust-analyzer.check.command"]="clippy"
settings["cmake.sourceDirectory"]="$"+"{workspaceFolder}/src/plasma"
settings_path.write_text(json.dumps(settings,indent=2)+"\n")
ignore=(root/".gitignore").read_text()
ignore=re.sub(r"# KERO snapshots are tracked; host runtime state is local\.\n/\.kero/\.runtime/\n","",ignore)
for line in ["/AGENTS.md","/.actrc","/src/cargo/target/"]:
    if line not in ignore:ignore+="\n"+line
(root/".gitignore").write_text(ignore.strip()+"\n")
for name in ["README.md","src/README.md","src/ANIMATION_VALIDATION.md"]:
    p=root/name
    if not p.exists():continue
    value=p.read_text()
    for a,b in [
        ("src/Cargo.toml","src/cargo/Cargo.toml"),
        ("src/Cargo.lock","src/cargo/Cargo.lock"),
        (".cargo/config.toml","src/cargo/config.toml"),
        ("(cd src && cargo build --locked -j 4)","cargo --config src/cargo/config.toml build --locked --manifest-path src/cargo/Cargo.toml -j 4")
    ]:value=value.replace(a,b)
    p.write_text(value)
assert (root/"src/app/main.rs").is_file()
assert (root/"rules/languages/rust/language/comments.md").is_file()
assert (root/"ci/run.sh").is_file()
assert not (root/"src/Cargo.toml").exists()
assert not (root/".kero").exists()
assert "publish = false" in (root/"config/project.toml").read_text()
data=tomllib.loads((cargo/"Cargo.toml").read_text())
assert len(data["workspace"]["members"])==4
for member in data["workspace"]["members"]:
    assert (cargo/member/"Cargo.toml").resolve().is_file(),member
assert (cargo/data["patch"]["crates-io"]["bevy_vrm"]["path"]/"Cargo.toml").resolve().is_file()
subprocess.run(["cargo","--config","src/cargo/config.toml","metadata","--format-version","1","--no-deps","--manifest-path","src/cargo/Cargo.toml"],check=True,stdout=subprocess.DEVNULL)
print("Companion migrated to current Template shape.")
