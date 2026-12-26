---
name: resinsupport-performance
description: "Use when a ResinSupport change is slow, blocks the window, runs long work on large meshes, or must keep building for the browser. Covers the window thread, per-frame work, measuring a speed-up and staying wasm-friendly."
---

# Performance, threads and wasm

## Do not block the window
- Work that can take long on a big mesh (import, a whole-model pass, later slicing) must not stall the frame. Keep per-frame work proportional to what changed: the renderer uploads a mesh once per model (`crates/ui-egui/src/gpu.rs`), a placement only changes a matrix, picking goes through the BVH in model coordinates, and the pointer's pick is cached until the pointer, camera or scene revision changes (`crates/ui-egui/src/supports.rs`).
- A gizmo drag runs `model.place` every frame; what it costs (the scene bounds from every vertex) must stay linear and allocation-light.

## Measure before you claim a speed-up
Time a release build (`cargo run --release -p resinsupport -- model.stl`) on the same model before and after, alternating runs, and report medians with the range, the machine and the model's triangle count, with proof nothing changed (same bounds, volumes, counts).

## The browser build
- Everything below the apps stays buildable for `wasm32-unknown-unknown`: no `std::fs` outside `io` and the apps, files read and written through `io::files` (memory in the browser), and no dependency that cannot build there (tiny-skia and sys-locale can). `cargo xtask wasm`, part of `cargo xtask ci`, checks it (`rustup target add wasm32-unknown-unknown` once).
- eframe's render pass has one sample and no depth buffer in the browser: 3D is drawn off screen and copied into it (`crates/ui-egui/src/gpu.rs`), on the desktop too.
- `Instant`, `SystemTime`, threads and a blocking wait compile there but panic when they run: try a change there in a browser (`.agents/skills/resinsupport-running/SKILL.md`).
- Long work there goes to the page's worker, as an `engine::offload` task with a native test that it gives the same result (`docs/architecture.md`, The browser).
- Application code is Rust only.
