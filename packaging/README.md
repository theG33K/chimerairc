# Packaging ChimeraIRC

`build-installer.ps1` builds a release and writes, to `dist\`:

* `ChimeraIRC-<version>-x64.msi` - a per-user installer (no administrator rights): the program in
  `%LocalAppData%\Programs\ChimeraIRC`, a Start menu shortcut and an entry in Settings > Apps. Upgrades replace the
  old version; removing it leaves your settings in `%AppData%\ChimeraIRC`.
* `ChimeraIRC-<version>-x64-portable.zip` - the exe, licence and a readme; no installation.

The version is the one in `Cargo.toml` and is also written into the exe's properties.

## Tools

cargo, and the WiX Toolset 5 command line. The script looks for it under `tools\` (not part of the repository):

```powershell
# one time, from the repository root (the packages are from nuget.org)
Invoke-WebRequest https://www.nuget.org/api/v2/package/wix/5.0.2 -OutFile tools\dl\wix.zip
Invoke-WebRequest https://www.nuget.org/api/v2/package/WixToolset.UI.wixext/5.0.2 -OutFile tools\dl\ui.zip
Expand-Archive tools\dl\wix.zip tools\wix; Expand-Archive tools\dl\ui.zip tools\wixui
```

(With a .NET SDK, `dotnet tool install --global wix` and `wix extension add WixToolset.UI.wixext` also work; then
pass `-WixDir` accordingly or edit the script.) `-SkipMsi` makes just the ZIP and needs no WiX.

## Signing

Unsigned files work, but Windows SmartScreen warns about them. To sign the exe and the MSI with a code-signing
certificate (a `.pfx` file from a certificate authority):

```powershell
$env:CHIMERA_SIGN_PASSWORD = Read-Host "PFX password"   # only in this session; the script never stores it
.\packaging\build-installer.ps1 -Sign -Pfx C:\keys\mycert.pfx
```

The signature is timestamped (`-TimestampUrl`, DigiCert by default; pass `""` for none), so it stays valid after the
certificate expires. A self-signed certificate signs fine but Windows will not trust it, which is only good for
testing. The signing step was tested with a throw-away self-signed certificate; no real certificate was used.

## The Linux tarball

`packaging/linux/build-tarball.sh` builds the terminal client as one static program (the musl target, so nothing of
the system's libraries is needed) and writes `dist/chimerairc-tui-<version>-linux-x86_64.tar.gz` and a `.sha256` file.
Inside: the program, `LICENSE`, `README.txt` and an example `tui.ini.example`. The archive is made the same way every
time (sorted, no owner, fixed dates). The release workflow does this on Ubuntu for every version tag.

You need `musl-gcc` and the Rust musl target; on Arch Linux `pacman -S rust-musl musl`, on Debian and Ubuntu
`apt install musl-tools` and `rustup target add x86_64-unknown-linux-musl`. (`rust-toolchain.toml` pins the Windows
toolchain: use `RUSTUP_TOOLCHAIN=stable` with rustup.)

```sh
packaging/linux/build-tarball.sh
```

## The icon

`packaging\chimerairc-logo.webp` is the artwork. `packaging\make-icon.ps1 -Source packaging\chimerairc-logo.webp -OutIco crates\chimerairc-gui\assets\chimerairc.ico` makes the multi-size icon from it (16 to 256 pixels, the dark area outside the rounded square made transparent). Windows PowerShell with the Windows WebP codec is enough; nothing is installed.

## The toolbar icons

Both themes use toolbar icons drawn for ChimeraIRC: `packaging\make-toolbar-icons.ps1` draws them (light strokes for the dark theme, dark strokes for the light one, bright accents, anti-aliased with an alpha channel) into `assets\toolbar_dark_16.bmp` / `_32` / `_48` and `toolbar_light_...` for the screen's scale; they are built into the exe and swapped when the theme changes. HydraIRC's original `assets\toolbar.bmp` stays as a fallback.

## Code signing and the release workflow

Releases are built, signed (through SignPath) and published by `.github/workflows/release.yml` when a version tag is pushed; see `packaging\signpath\README.md`. `build-installer.ps1 -ExePath <exe>` packages an exe that is already built, and falls back to the `wix` command line tool when there is no copy under `tools\`.
