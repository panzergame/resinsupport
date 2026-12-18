# Contributing

ResinSupport is written in Rust, with [egui](https://github.com/emilk/egui) and
[wgpu](https://wgpu.rs) for the window. Code, bug reports and print reports are all welcome.

## Build and run

You need Rust 1.95 or later ([rustup](https://rustup.rs)).

```sh
git clone https://github.com/panzergame/resinsupport.git
cd resinsupport
cargo run -p resinsupport -- part.stl
```

## Before sending a change

```sh
cargo xtask fast   # the checks and tests for what you changed: before each commit
cargo xtask ci     # everything a change must pass: before opening a pull request
```

Some tests draw with the GPU. On Linux without one, install Mesa's software Vulkan driver
(`mesa-vulkan-drivers` on Debian and Ubuntu).

## How the code is organised

- [`docs/architecture.md`](https://github.com/panzergame/resinsupport/blob/master/docs/architecture.md):
  the crates, their layers, and how a feature is built.
- [`docs/features.md`](https://github.com/panzergame/resinsupport/blob/master/docs/features.md):
  what the app does, as user stories. Its **Not yet** stories make the [roadmap](roadmap.md).
- [`AGENTS.md`](https://github.com/panzergame/resinsupport/blob/master/AGENTS.md): the project's
  rules, each with the check that enforces it, for people and coding agents alike.

A few rules matter before you write any code:

- **Licence.** ResinSupport is GPL-3.0-or-later. Code taken from elsewhere must be
  GPLv3-compatible, keep a header naming its source, and get a row in `ATTRIBUTION.md`.
  Nothing may come from proprietary slicers.
- **Never crash.** Files and inputs are treated as hostile: no `unwrap`, `expect` or `panic` in
  non-test code.
- **Everything is undoable**, and every word on screen comes from the message catalog
  (`assets/locales/en.json`).

## The user guide

This guide is an [mdBook](https://rust-lang.github.io/mdBook/) in `docs/book`. Each page has an
edit button at the top right. Some pages are generated from the app (the shortcuts, mouse
mappings, printer list, command-line help and roadmap): don't edit those, change the source.

```sh
cargo xtask docs --fix   # rewrite the generated pages, check links, build into target/book
mdbook serve docs/book   # preview at http://localhost:3000
```
