# Projects

A project (`.rsup`) keeps your plate as you left it: the models, their names and placements,
supports (with any paths you edited), braces, labels, per-model slicing settings, and which
models are hidden.

| Key | Does |
|---|---|
| <kbd>Ctrl+S</kbd> | Save |
| <kbd>Ctrl+Shift+S</kbd> | Save as |
| <kbd>Ctrl+O</kbd> | Open |

You can also open a project from the command line: `resinsupport plate.rsup`.

When you save over a project, the previous file is kept beside it as a `.bak`. A save never
leaves a half-written file behind.

A project opens exactly where it was saved. Your printer, support and print settings aren't in
the project: they're your preferences, and the same in every project.

A project saved by a newer version of ResinSupport is refused with a message rather than read
wrongly.

## Get unsaved work back

ResinSupport keeps a copy of your unsaved work by itself, a second after you stop changing the
scene. After a crash or a power cut, the next start offers it:

- **Recover** opens the copy, still unsaved. **Save** then writes the project it came from.
- **Discard** deletes it.
- **Not Now** asks again next time.

Your own file is never touched, and saving deletes the copy.

## Start a new plate

**File › Clear Scene** removes everything from the plate. It can be undone.
