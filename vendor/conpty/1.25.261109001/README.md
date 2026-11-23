# Microsoft ConPTY 1.25.261109001 (x64)

`conpty.dll` and `OpenConsole.exe` from Microsoft's NuGet package
**Microsoft.Windows.Console.ConPTY 1.25.261109001** (publisher Microsoft, licence MIT, project
<https://github.com/microsoft/terminal>, the Windows Terminal 1.25 console host). Kaava ships them
next to `kaava-supervisor.exe`, exactly as Windows Terminal ships them next to its own exe, so that
every session runs under this OpenConsole instead of the inbox `conhost.exe` in System32.

| | |
|---|---|
| Source | `https://api.nuget.org/v3-flatcontainer/microsoft.windows.console.conpty/1.25.261109001/microsoft.windows.console.conpty.1.25.261109001.nupkg` |
| Package | Microsoft.Windows.Console.ConPTY 1.25.261109001 (1,763,943 bytes) |
| nupkg sha512 (base64) | `wA6Fbai2mUlsF2J+pmtWEoRTHiAisIGobFxJ9u4r9XFEug9JnOn0zucPLIb/ez93Jm4JUXr8pj+XAswWZpzLXg==` (matches nuget.org's published hash) |
| Retrieved and verified | 2026-11-23 |

| File | From the package | Size | FileVersion | SHA-256 |
|---|---|---|---|---|
| `x64/conpty.dll` | `runtimes/win-x64/native/conpty.dll` | 119,608 | 1.25.2611.09001 | `e971856f89748dc3b458125e9afdd79b5e9574a7c937676116d3cbbd3b71f492` |
| `x64/OpenConsole.exe` | `build/native/runtimes/x64/OpenConsole.exe` | 1,089,336 | 1.25.2611.09001 | `b17e48b07ef153b420f0a6e178bacd31fb4c3390e21ae746586213fc0719a775` |

Both files carry valid Authenticode signatures (`Get-AuthenticodeSignature`: Valid, "Signature
verified."): signer `CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington,
C=US`, issued by `CN=Microsoft Code Signing PCA 2024`, certificate thumbprint
`AB172913A2960A224809EE8A0C371CD47A079B72`, timestamped by the Microsoft Time-Stamp Service.
The package was extracted with `unzip`; nothing in it was run during verification.

`Microsoft.Windows.Console.ConPTY.nuspec` is the package's own manifest (licence expression `MIT`).
The package carries no licence file of its own, so `LICENSE` is the MIT licence text of the
microsoft/terminal repository it is built from (`Copyright (c) Microsoft Corporation`).

## How the files are used

- `crates/kaava-supervisor/build.rs` checks both files against the SHA-256 values above (a
  replaced binary fails the build) and copies them into `target/<profile>/`, next to
  `kaava-supervisor.exe`, so `cargo build` and `pnpm dev` / `pnpm build` / `pnpm tauri build`
  (via `apps/desktop/scripts/prepare-supervisor.mjs`) run sessions under them. Only for an x64
  target (the files are x64); for another it warns and copies nothing. A copy that is already
  identical is left alone, so a running supervisor (which holds both files open) never blocks a
  rebuild. Test binaries live in directories of their own, so tests that host sessions load the
  bundle from this directory (`dll_search::use_conpty_from`); tests of the real exe use the copy
  beside it.
- `apps/desktop/src-tauri/tauri.bundle.json` lists them as bundle resources (installed next to
  the app's executables) for `pnpm tauri build --config src-tauri/tauri.bundle.json`.
- The supervisor loads `conpty.dll` by its full path from its own directory, and only when
  `OpenConsole.exe` is beside it (`dll_search::load_conpty` in
  `crates/kaava-supervisor/src/dll_search.rs`); portable-pty's later bare-name load then gets that
  module. DLL search is restricted to System32, so without the whole bundle (no `conpty.dll`, or
  one without `OpenConsole.exe`, which would silently start the inbox conhost itself) sessions use
  kernel32's inbox ConPTY, and nothing is ever loaded from PATH. `supervisor.log` says which host
  the sessions get.

To update: download the new package, verify its hash against nuget.org and both signatures, put
the files in a new `vendor/conpty/<version>/` directory with this README updated, and change the
path and hashes in `build.rs`.
