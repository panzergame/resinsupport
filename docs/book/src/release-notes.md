# Release notes

Each release is on the
[GitHub releases page](https://github.com/panzergame/resinsupport/releases), with its notes:
new features, fixes, changes in behaviour and known limits. The newest is always at
[releases/latest](https://github.com/panzergame/resinsupport/releases/latest).

## Versions

ResinSupport is at `0.x`: it works, but it's young. A minor version (`0.2`, `0.3`) brings new
features and, while on `0.x`, may change how things behave; the notes explain what changed. A
patch version (`0.2.1`) only brings compatible fixes.

`resinsupport --version` prints the version you have.

## Check a download

Each release has a `SHA256SUMS.txt`. Download it next to your package and run:

```sh
sha256sum --check --ignore-missing SHA256SUMS.txt
```

On macOS, use `shasum -a 256 --check --ignore-missing SHA256SUMS.txt`.

## Projects across versions

Projects saved by earlier versions open in later ones. A project saved by a newer version is
refused with a message rather than read wrongly.
