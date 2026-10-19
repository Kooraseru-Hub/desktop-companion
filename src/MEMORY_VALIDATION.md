# First memory reduction — October 18, 2026

The starting implementation is preserved at commit `a394135137b25a04261ee60e784d29b9d2249ffc` on the private `Kooraseru/desktop-companion` repository's `source` branch.

## Cause and change

The local Mambo file is 22.24 MiB on disk, but its three face primitives each contain 192 morph targets over 4,521 vertices. Bevy expands each target vertex into a 48-byte position/normal/tangent record. One complete set of those three morph arrays is approximately 119 MiB before ordinary mesh data, driver allocation granularity, and temporary copies.

The loader previously retained original meshes in both worlds. Joint-table compaction then cloned the geometry into replacement meshes, also retaining their CPU arrays after GPU extraction. Consequently, unused original GPU buffers and redundant CPU geometry contributed substantial memory overhead.

Mesh loading now starts in `MAIN_WORLD` only. Preparation uploads the geometry that will actually be drawn: compacted replacements for oversized skins, or the original mesh for rigid/already-small skins. Final drawing meshes use `RENDER_WORLD` only, allowing Bevy to move their vertex/morph data into upload preparation and release the CPU copy afterward. Original oversized meshes remain available as CPU source assets. Morph targets, vertex weights, textures, rendering resolution, and IK behavior are preserved.

## Measurements

Same local debug build configuration, NVIDIA RTX 2060/Vulkan, same model, same selected 1920 × 1080 logical frame, no continuous screenshot readback. Independent bounded runs were sampled every 0.5 seconds. The per-user persistent instance was stopped during these tests and its stopped state was preserved.

| Steady-state metric | Original, ~20 s | Optimized, ~60 s | Optimized, ~25 s |
| --- | ---: | ---: | ---: |
| Proportional set size (`smaps_rollup/Pss`) | 854.1 MiB | 590.6 MiB | 610.6 MiB |
| Resident set (`smaps_rollup/Rss`) | 897.1 MiB | 633.6 MiB | 653.6 MiB |
| Anonymous resident memory | 488.2 MiB | 353.3 MiB | 373.2 MiB |
| Resident `/dev/nvidiactl` mappings | 250.1 MiB | 122.1 MiB | 122.1 MiB |
| Approximate `status/VmRSS` sampled peak | 1,147.3 MiB | 755.8 MiB | 775.9 MiB |

This is about 244–263 MiB / 29–31% less proportional memory in the two steady-state comparisons. The second optimized run lasted 30 seconds and froze its detailed mapping sample five seconds before exit to exclude teardown. These are Linux process-accounting measurements, not a promise that every task manager or GPU-memory display reports the same value. `status/VmRSS` and the detailed mapping totals differed notably with NVIDIA device mappings on this machine; comparisons use the same counters rather than mixing them. The user's observed approximately 855 MB aligns closely with this baseline PSS, but the task manager's exact accounting method was not established.

An intermediate test that only released replacement CPU data reduced PSS to 721.6 MiB. Deferring upload of original geometry produced the larger final improvement. This identifies avoidable copies rather than establishing or excluding a long-term leak.

CPU over the last approximately 7.5 seconds was around 19–21% of one logical CPU, or roughly 1.6–1.8% normalized over this machine's 12 logical CPUs. No statistically significant CPU improvement or regression is claimed from these short runs.

## Verification

Seven unit tests pass, with formatting and Clippy warnings denied. New declarative cases cover rigid meshes, small skins, and oversized skins: only drawn geometry is marked for GPU upload, extraction releases CPU morph arrays, and the uploaded morph deltas remain intact. Existing checks retain skin influences and foot IK behavior.

Before/after deterministic captures at animation time 1.5 seconds were pixel-identical at 480 × 560. The optimized 60-second native walking run exited cleanly. A short-run sample that included teardown was rejected: it misleadingly suggested a 55% reduction. The steady-state figures above exclude that result. CPU in the 60-second run was about 18.7% of one logical CPU; the second run measured about 18.9%. Long-term stability and models beyond Mambo require additional measurements.

Ignored local evidence includes `build/memory-before.json`, `build/memory-cpu-release.json`, `build/memory-after-60s-unfiltered.json` (its final sample remained live), `build/memory-steady.json`, `build/memory-profile.log`, and the before/after PNG captures. These contain host-specific process mappings or personal-model renders and are not uploaded.

Remaining costs include the CPU source morph arrays, the active GPU morph data, engine/driver code and caches, and render/compositor resources. A lower memory budget will need further profiling; this pass avoids sacrificing expressions or reducing image quality.
