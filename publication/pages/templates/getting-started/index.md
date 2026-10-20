# Getting started

Desktop Companion currently targets KDE Plasma on Wayland. Follow the
[development instructions](https://github.com/Kooraseru/desktop-companion/blob/source/README.md)
for local building, launching and choosing your own permitted model asset.

Application dependencies and CI builds are configured in `src/build.toml` and
`src/ci/`. Repository publication settings live in `config/project.toml`.
Use GitHub Local Actions for local workflow execution, following the repository's
local-testing contract. Local CI generates artifacts and does not publish.
