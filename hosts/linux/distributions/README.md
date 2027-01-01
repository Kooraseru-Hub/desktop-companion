# Host distribution definitions

Each `hosts/<host>/distributions/<name>/build.json` declares one build environment.
The host and distribution identity come from its folders. The `build` object owns
runner, compiler, target, environment, and probe settings. An optional `image`
object owns its pinned base, package requirements, recipe, inventory, and probes.
Do not repeat `name`, `host`, image identity, or context root in declarations.

The owning directory supplies `validation.json` for its platform constraints.
Fabricator discovers and validates these declarations; it does not maintain a
second environment catalogue. Source configuration selects environment identities
through `build.targets` and optional image output through `images.names`.
Application builds retain the host-owned `targets/<architecture>/target.json` and
`build.luau` contract. A compiler environment does not establish an application
runtime implementation or native platform acceptance.

The shared Dockerfile here installs the selected common and compiler packages in
one host-owned recipe. There are no duplicate Dockerfiles for compiler profiles.
The host directory also owns package-manager integration and compiler smoke inputs.
Lune remains on the runner, outside these compilation containers.

Image inputs are read at the selected source revision and included in artifact
fingerprints. Base images are pinned by digest; installed package inventories
record mutable repository results. Images are workflow artifacts, not registry
publications. Ordinary application Linux packaging remains defined by this host's
application Dockerfile and build entry.
