# Third-party code

## HIDMaestro

The Windows virtual gamepad backend is included at
[`../third_party/HIDMaestro`](../third_party/HIDMaestro). It is MIT licensed;
keep its `LICENSE` and bundled third-party notices with every distribution.
It is a Git submodule, so clone with `--recurse-submodules` to fetch its source.

ControlON's Rust core and interface files use the root MIT license. New
dependencies must keep their own license notices and be listed here before
shipping.
