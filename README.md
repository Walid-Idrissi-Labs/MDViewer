<p align="center">
  <img src="assets/icon.png" width="120" alt="MDViewer icon">
</p>

<h1 align="center">MDViewer</h1>

<p align="center">A small, fast Markdown viewer and editor for macOS.</p>

MDViewer is a native macOS app written in Rust. It calls AppKit and WebKit directly, so the
whole app builds and signs in one short step. There is no Electron and no web server.

| Dark | Light |
| --- | --- |
| ![MDViewer in dark mode](assets/screenshots/dark.png) | ![MDViewer in light mode](assets/screenshots/light.png) |

## Features

- Write, Split and Preview in one window, with a switch in the title bar. Split starts
  centred, the divider can be dragged and highlights on hover, and the preview follows the
  editor as you type.
- In Split, the two panes scroll together, anchored at the top of the document.
- Light and dark mode. Use the sun or moon button next to the mode switch, or the
  MDViewer menu. The app and the rendered page change together.
- GitHub-flavored Markdown: tables, task lists, footnotes, strikethrough and YAML front
  matter. Front matter is hidden from the rendered page.
- Zoom the text of both modes with Command-Plus, Command-Minus and Command-0.
- Native documents. AppKit handles open, save, undo and the prompt before unsaved changes
  are closed. Markdown files open from Finder.
- Unsaved changes show a `*` before the file name in the title bar, next to the standard
  macOS dot, and closing or quitting asks to save.
- Content JavaScript is off, so a Markdown file cannot run scripts. The page runs only the
  app's small scroll-sync script.
- A small binary. Release builds are a few hundred kilobytes.

## Requirements

macOS 11 or later. To build, install Rust with [rustup](https://rustup.rs). The Xcode command
line tools provide the linker and `codesign`.

## Build

```sh
./build.sh
open MDViewer.app
```

`build.sh` builds a release binary, puts it in `MDViewer.app`, copies the icon and signs the
app locally.

## Use

Open any `.md` or `.markdown` file with MDViewer, or drag it onto the icon. To make MDViewer
the default app for Markdown files, select a file in Finder, press Command-I, and choose
MDViewer under "Open with".

Switch between Write, Split and Preview with the control in the title bar, the View menu,
or Command-1, Command-2 and Command-3.

## License

MIT. See [LICENSE](LICENSE).
