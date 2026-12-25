## Install

| Platform | Download |
|---|---|
| Linux x86_64 | `resinsupport-{version}-linux-x86_64.AppImage`: `chmod +x` it and run it. |
| Windows x64 | `resinsupport-{version}-windows-x64.exe`: run it; no installer. |
| macOS (Apple silicon and Intel) | `resinsupport-{version}-macos-universal.dmg`: drag ResinSupport to Applications. |

The packages are not signed. macOS refuses the first launch: try to open it once, then
System Settings > Privacy & Security > Open Anyway (or run `xattr -dr com.apple.quarantine /Applications/ResinSupport.app`).
Windows SmartScreen may warn about an unknown publisher: More info, then Run anyway.

Check a download against `SHA256SUMS.txt`: `sha256sum --check --ignore-missing SHA256SUMS.txt`.
