# Concord

Official project: https://github.com/concord-net/concord

Bundled revision: `1a5fa60285bc2a864a5cd539c55a81f13b31eba0`, the `concord` submodule of upstream FlClash v0.9.6 (`dc3f620`), built for x86_64-pc-windows-msvc by `.github/workflows/concord.yml` the way upstream's build does (`xtask dist`).

Files: `concord.exe` (the core) and `concord_tsnet.dll` (its Tailscale library, loaded from beside it). The release workflow checks both against the SHA-256 values in the build's `dist.json` before bundling them.

The core is an independent GPL-3.0 program; its corresponding source is the revision above. See this package's GPL license text.
