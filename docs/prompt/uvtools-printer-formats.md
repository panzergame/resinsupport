# Prompt: port UVtools' printer file formats

Port UVtools' writers and readers for the printer files ResinSupport cannot write yet, so that
every bundled printer can be exported for. Work through the phases below in order, one change
per phase. Before each one, read `AGENTS.md` and the skills it routes to: `resinsupport-file-formats`,
`resinsupport-ground-rules`, `resinsupport-crash-safety` and `resinsupport-tests`, plus
`resinsupport-preferences`, `resinsupport-commands` and `resinsupport-ui-text` for phase 0.

## What is settled

- **Source.** UVtools (https://github.com/sn4k3/UVtools) at `940a9db`, under
  `UVtools.Core/FileFormats/`. Its code may be ported. A ported file is AGPL-3.0: its header says so
  and names the source files and the commit. Its `ATTRIBUTION.md` row names AGPL-3.0, and the
  licence text is already in `licenses/LICENSE-AGPL-UVtools`.
- **Template.** The encrypted CTB port, `crates/io/src/ctb/encrypted.rs`. It shows the header, the
  writer from a `SlicedJob` to bytes, the bounded reader beside it, and the AGPL attribution row.
  Its tests in `crates/io/src/ctb.rs` (round trip, section order, hostile input) are the pattern for
  every new format.
- **Which file each printer needs.** It is already known. The 154 bundled printers
  (`crates/engine/src/printer_catalog.rs`, converted from UVtools 7.1.2's PrusaSlicer profiles) carry
  the file they read as `printer.file_format`, by UVtools' extension (`crates/slice/src/settings.rs`,
  `FileFormat`, `FILE_FORMATS`). `file.export_ctb` refuses any printer whose format is not `ctb`.
- **Reused as they are.** The layer runs (`resin_slice::Run`), the previews (`ctb::Previews`,
  rendered by the UI) and `io::write_atomic`.

## The bundled printers by file

| Phase | `file_format` | UVtools source | Printers |
|---|---|---|---|
| done | `encrypted.ctb` | `CTBEncryptedFile.cs` | 21 (Elegoo Jupiter, Mars 3 and later, Saturn 2 and later) |
| 1 | `ctb`, `photon`, `gktwo.ctb` | `ChituboxFile.cs`: v2 to v5; magic `0x12FD0086` (v2, v3), `0x12FD0106` (v4, v5), `0xFF220810` (GKtwo); `PrintParametersV4`; `CtbRleCodec.cs`. `.photon` is the 1-bit CBDDLP layout | 28 plain CTB (Creality LD, Elegoo Mars and Saturn 1, …), Anycubic Photon, UniFormation GKtwo |
| 2 | `goo` | `GooFile.cs` (V3.0) and `GooV5File.cs` (V5.0–V5.2: per-panel layers, `VufCodec`) | 10 Elegoo (Mars 4 and 5, Saturn 4; Jupiter 2 on V5) |
| 3 | `pws` … `m5sp`, `pwmb` | `AnycubicFile.cs`: versions 1 and 515–518; the PWS and PW0 RLE; previews by version; `BitPlaneRle.cs` | 21 Anycubic |
| 4 | `zip`, `pm4u`, `pm7`, `pm7m`, `pwsz`, `pp1`, `pp1m` | `ChituboxZipFile.cs` (Phrozen, Wanhao, Kelant), `KlipperFile.cs` (Uniz IBEE (Klipper)), `AnycubicZipFile.cs` (magic `ANYCUBIC-PWSZ`, JSON settings, `AnycubicZipRleFormat`) | 12 `zip`, 6 Anycubic |
| 5 | `cxdlp`, `cxdlpv4` | `CrealityCXDLPFile.cs`, `CrealityCXDLPv4File.cs`, `ColumnLines.cs` | 13 Creality Halot and CT |
| 6 | `svgx`, `cws`, `rgb.cws`, `xml.cws` | `FlashForgeSVGXFile.cs`, `CWSFile.cs` (zip of PNG layers and G-code; three flavours) | 9 FlashForge and Voxelab, 11 Nova3D and Wanhao D7 |
| 7 | `fdg`, `lgs*`, `osf`, `nanodlp`, `sl1`, `n4`, `n7`, `phz`, `jxs`, `zcode`, `zcodex`, `qdt` | the file of the same name: `FDGFile`, `LGSFile`, `OSFFile`, `NanoDLPFile`, `SL1File`, `AnetFile`, `PHZFile`, `JXSFile`, `ZCodeFile`, `ZCodexFile`, `QDTFile` | the remaining 22, one to four each |
| 8 | tilting-vat motion | `HaveTiltingVat` and the motion each `OnBeforeEncode` forces | Saturn 4 Ultra, Mars 5 Ultra, and others UVtools names |

`zip` stands for several UVtools classes. The catalog keeps only the extension, so phase 4 first has
to record which class each `zip` printer's profile names (its `FILEFORMAT_*` note in the `.ini`),
in `xtask/src/printer_catalog.rs` and the catalog.

## Phase 0: groundwork, its own change

- **Export command.** Add `file.export_print` with `path` and an optional `format` (a `FileFormat`
  id, default the printer's). The path's extension must match the format. Keep `file.export_ctb`,
  working through the new command. Ctrl+E, the File menu and Slice edition's ribbon then export the
  printer's file, named in the save dialog, and are dimmed with their reason only for a format no
  writer handles yet.
- **One writer table.** A module in `crates/io` maps each `FileFormat` to its writer, its reader,
  its preview sizes and its options (version, key). `ctb::Previews` becomes per-format preview
  sizes, and the UI renders the sizes the format asks for.
- **Versions.** A format with versions (CTB 2–5, GOO V3 or V5, Anycubic 1 or 515–518) takes the
  version from the printer: UVtools' profile notes give it, so record it in the catalog as phase 0
  needs. The 28 `ctb` printers that UVtools gives v3 or v4 are written as v2 today; that stays so
  until phase 1, behind the same setting.
- **Docs.** Update `docs/features.md`, `docs/architecture.md` (the command table) and `ROADMAP.md`.

## Each format phase, the same steps

1. **Read the whole UVtools file and the codecs it uses.** For each header, settings block, layer
   table, preview and RLE, write down the field order, sizes, endianness, magic numbers and the
   values UVtools fills in from the job.
2. **Write `crates/io/src/<format>.rs`** (or `<family>/<variant>.rs`):
   - its AGPL header, naming the classes and methods ported;
   - a writer from a `SlicedJob` to bytes. It never writes to a path, takes time stamps and random
     keys as parameters, honours `cancel` and advances `progress` per layer;
   - a bounded reader beside it: every offset checked, counts and zip entries capped before
     allocating, nothing panics. Where UVtools repairs a broken file, refuse it instead and say so
     in the header.
3. **Map the job onto the fields exactly as UVtools does.** That covers bottom and normal exposure,
   the waits (before cure → the job's `light_off`; after cure and after lift → 0 until ResinSupport
   has them), the two-phase lift and retract (`Phases::from_travel`, or what UVtools keeps when a
   format has one phase), PWM, anti-aliasing, mirroring and the per-layer settings flag
   (`Layer.IsUsingGlobalParameters`). Wherever ResinSupport deliberately writes something else,
   say so in a comment.
4. **Tests** (`resinsupport-tests`):
   - round trip: a job's settings, layers and previews read back unchanged;
   - section order and sizes against the UVtools source, as in `encrypted_sections_follow_one_another`;
   - the layer codec: every run-length class, random runs, runs that must cover the screen;
   - hostile input: every truncation, random bit flips, every offset and count set out of range;
     each one is an error, never a panic;
   - the engine's export test covers the new format, and `hostile_params_never_panic` covers its id.
5. **Cross-check with UVtools.** Export a cube and the letter F for one bundled printer of the
   format. Read them with UVtools (`UVtoolsCmd print-properties`, `extract`, `compare`) and check
   that the header, settings, layers and previews come back as written. Note the UVtools version in
   the commit. Files UVtools produced may become test reference data, with the tool and version
   noted beside them.
6. **Attribution and docs.** Add the `ATTRIBUTION.md` row (AGPL-3.0, © UVtools contributors, the
   files and `940a9db`). Update `docs/features.md`, and add a `ROADMAP.md` line with an unticked
   box for printing it on a real machine: unconfirmed until someone prints it.
7. **Gate.** `cargo xtask fast` before each commit, `cargo xtask ci` before calling the phase done.

## Notes per phase

- **Phase 1 (CTB v3, v4, v5, Photon, GKtwo).** These share v2's code in `crates/io/src/ctb.rs`.
  v4 and v5 add `PrintParametersV4` and the resin parameters (v5 only). UVtools replaces a 0 layer
  key with a random one; take it as a parameter instead (`CtbOptions`), so tests stay reproducible.
  `.photon`/CBDDLP stores bit planes per anti-aliasing level (`BitPlaneRle.cs`), not the CTB RLE.
- **Phase 2 (GOO).** Check UVtools' V3.0 header against mslicer's `format/goo_format` (GPL-3.0),
  which also writes V3.0. In V5, the panel split depends on the machine (`PartitionCount`): take it
  from the printer, not from its name.
- **Phase 3 (Anycubic).** The version, preview size and RLE (PWS or PW0) follow from the
  extension, in `AnycubicFile`'s switch statements. Keep that table in one place, one row per
  extension. The file extension itself names the machine: `plate.pwmx`.
- **Phases 4 and 6 (zip containers).** These need a zip writer and reader that are pure Rust and
  wasm-friendly (the `zip` crate, deflate only), plus a PNG encoder for the layers (the `png`
  crate). Say which crates you add and why. Bound the reader: entry count, uncompressed sizes and
  entry paths.
- **Phase 5 (CXDLP).** Layers are stored as column runs (`ColumnLines.cs`), so the job's row runs
  need transposing. Do it per layer, without a whole-screen image where the runs allow it
  (`resinsupport-performance`).
- **Phase 8 (tilting vat).** Add a `tilting_vat` flag to the printer profile. It is a new option, so
  it needs a legacy value and a place on the Printer tab; the catalog sets it where UVtools would.
  Then apply UVtools' motion override in every writer that has one. Don't detect it from the
  machine name.

## Done means

Every bundled printer has a file ResinSupport writes, round-trips, reads back bounded, and that
UVtools reads as written. Each format is a separate change with its attribution row, and
`cargo xtask ci` passes. No format is called printable until it has been printed.
