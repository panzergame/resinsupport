# Licence and credits

ResinSupport is free software, released under the
[GNU General Public License, version 3 or later](https://github.com/panzergame/resinsupport/blob/master/LICENSE).
You may use it for anything, study and change it, and share it, changed or not, under the same
licence.

## Credits

ResinSupport builds on the work of other free software projects. Each ported file names its
source, and
[`ATTRIBUTION.md`](https://github.com/panzergame/resinsupport/blob/master/ATTRIBUTION.md) lists
them all with their licences.

- **[SolidCraft](https://github.com/bherbruck/solidcraft)** (MIT or Apache-2.0): the camera and
  mouse mappings, the gizmos, the design system and UI kit, the keymap, undo and redo, and the
  release packaging.
- **[UVtools](https://github.com/sn4k3/UVtools)** (AGPL-3.0): the printer file formats (CTB,
  GOO, CBDDLP), the two-phase lift model, and the bundled printer profiles.
- **[mslicer](https://github.com/connorslade/mslicer)** (GPL-3.0): the anti-aliased layer rasterizer and
  the print time per layer.
- **[Liberation Sans](https://github.com/liberationfonts/liberation-fonts)** (SIL Open Font
  License): the letters of raft labels.

ResinSupport is also built from many Rust libraries.
[`THIRD-PARTY-LICENSES.txt`](https://github.com/panzergame/resinsupport/blob/master/THIRD-PARTY-LICENSES.txt)
lists them with their licences. The program carries all these texts: `resinsupport --licences`
prints them. On Windows, write them to a file from the Command Prompt:
`resinsupport-windows-x64.exe --licences > licences.txt`.

The licence texts are in
[`licenses/`](https://github.com/panzergame/resinsupport/tree/master/licenses).
