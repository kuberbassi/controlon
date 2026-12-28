# Third-party code

## ViGEm

- [`Nefarius.ViGEm.Client`](https://github.com/nefarius/ViGEmClient) is the
  Windows client library used by `windows/ControlON.Windows.csproj`. It is
  MIT-licensed; preserve its copyright and license notice when redistributing
  the library or derived work.
- [ViGEmBus](https://github.com/nefarius/ViGEmBus) is a separate Windows
  virtual gamepad driver that users install on their PC. Download the
  [official ViGEmBus 1.22.0 installer](https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe).
  Its upstream project uses the BSD 3-Clause License and is archived; the
  ControlON installer does not bundle it.

ControlON's Rust core and interface files use the root GPL-3.0-only license. New
dependencies must keep their own license notices and be listed here before
shipping.

## Fonts and icons

- [Google Sans Flex](https://github.com/googlefonts/googlesans-flex) is bundled
  for the website and Windows interface under the SIL Open Font License 1.1.
  Its notice and license are included in each interface's `fonts` directory.
- [Material Symbols](https://github.com/google/material-design-icons) Rounded
  is bundled as a subset under the Apache License 2.0. Its license is included
  alongside the font in each interface's `fonts` directory.
- [Phosphor Icons](https://phosphoricons.com/) are bundled on the website under
  the MIT license. The notice is included in `site/phosphor-license.txt`.
