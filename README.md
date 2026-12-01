# ResinSupport

Prepare STL models for resin printers: view, place, support and slice. Pure Rust, egui + wgpu.

Step 1 (this): a 3D viewer with SolidCraft-style navigation, an origin grid and STL import.

## Download

| Platform | File |
|---|---|
| Linux x86_64 | [resinsupport-linux-x86_64.AppImage](https://github.com/panzergame/resinsupport/releases/latest/download/resinsupport-linux-x86_64.AppImage) |
| Windows x64 | [resinsupport-windows-x64.exe](https://github.com/panzergame/resinsupport/releases/latest/download/resinsupport-windows-x64.exe) |
| macOS (Apple silicon and Intel) | [resinsupport-macos-universal.dmg](https://github.com/panzergame/resinsupport/releases/latest/download/resinsupport-macos-universal.dmg) |

The packages are not signed: on macOS, right-click > Open the first time. Releasing: `docs/releasing.md`.

## Building

```sh
cargo run -p resinsupport -- part.stl   # files on the command line are imported; --help lists the options
cargo xtask ci                           # what every change must pass
```

Navigation (default Fusion mapping, others under View › Mouse Mapping): middle drag pans, Shift+middle or right drag orbits, the wheel zooms toward the cursor, middle double-click goes home. F fits, P toggles perspective, arrows turn the view, Ctrl+I imports. See `docs/architecture.md`.

Licensed MIT OR Apache-2.0. Parts are ported from SolidCraft; see `ATTRIBUTION.md`.
