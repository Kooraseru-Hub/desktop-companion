# Animation milestone — October 18, 2026

The static milestone in VALIDATION.md predates the live GPU presenter.

- A bounded native Wayland run presented 265 GPU frames over 12 seconds, exited cleanly, and reported maximum foot IK error below the six-decimal metre reporting precision. Its log and captures are local build artifacts (`build/live-idle.log`, `build/live-idle.png`, `build/idle-zero.png`). The user also observed breathing during this test.
- The bounded test was replaced with a persistent instance launched through `src/tools/dev.sh` in `$XDG_RUNTIME_DIR/desktop-companion`, without `--run-for`. It uses the same empty input region, no keyboard interactivity, and overlay layer-shell role as the previous host.
- Five unit tests cover joint-table compaction, alpha conversion, analytic IK lengths/reach handling, normalized rotation retargeting, and looping humanoid playback with planted feet. The playback fixture samples through 41.5 seconds and verifies that disabling IK exposes the hips-induced foot displacement.
- `cargo clippy --locked --all-targets -- -D warnings` passed. `cargo fmt --check` passed.

The 30 FPS setting is a cap, not a measured constant rate. No new CPU/GPU utilization benchmark or full input/stacking regression has been recorded for this animated presenter. Earlier static resource-use measurements do not describe this version. The default motion is newly authored; no Desktop Mate or Mate-Engine animation assets were imported. External VRMA interoperability beyond the implemented humanoid subset still needs testing with additional clips.
