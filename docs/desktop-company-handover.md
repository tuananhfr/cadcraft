# UbotCAD desktop: build and release from a company developer machine

This procedure covers the Windows desktop app only. The website, CAD web build,
web server and deployment credentials are not part of it. Nothing builds or uploads
automatically. Run each command yourself when you want that step.

## Company repositories and access

| Repository | Purpose |
| --- | --- |
| `git@gitlab.com:lpcteam/ubotcad.git` | Desktop source, packaging scripts and releases |
| `git@gitlab.com:lpcteam/erpcons-account.git` | PI licensing client of 0.10.0–0.10.5 only; from 0.10.6 sign-in goes through ubotbuild.com (`apps/cadcraft/src/licence`) |
| `git@gitlab.com:lpcteam/craft-fonts.git` | Redistributable fonts, pinned to a specific commit |

Each developer uses their own GitLab account and SSH key with access to these
repositories. No access to the former owner's GitHub account is required. Public
upstream dependencies such as `storytold/craft-libs` still come from GitHub.
Use the company `main` branch for the integrated UbotCAD source. It combines the
tested CAD fixes and upstream integration from `0ec20d5` with the desktop handover
from `b27d4f4`. The original `tuananhfr` desktop release and other work branches,
including `wip/v22-v31`, remain available in Git history; this integration does not
claim to include every separate work branch. The remote's default branch may still
be `tuananhfr`, so select `main` explicitly after cloning.

## One-time Windows setup

Install Git for Windows, Rust via rustup, Visual Studio 2022 Build Tools with
Desktop development with C++ and a Windows SDK, and the .NET SDK. Use Developer
PowerShell for VS so the compiler/linker and SDK are available. Windows x64 is
the supported output of the wrapper script.

```powershell
git clone git@gitlab.com:lpcteam/ubotcad.git cadcraft
git clone git@gitlab.com:lpcteam/craft-fonts.git craft-fonts
git -C craft-fonts checkout --detach b7dfde98c6d9d5db761c405732f9ef6d58bec192
cd cadcraft
git switch main
rustup toolchain install stable --profile minimal
rustup default stable
rustup target add x86_64-pc-windows-msvc
dotnet tool install --global wix --version 5.0.2
wix extension add -g WixToolset.UI.wixext/5.0.2
cargo fetch --locked
```

Rust must meet `rust-version` in Cargo.toml (currently 1.90). Keep the font checkout
at the pinned commit even if its default branch advances. The account dependency
remains pinned to `v0.4.2`; changing its hosting does not upgrade it or change PI
production configuration. Cargo uses Git CLI so the normal SSH agent/config works.

## Build locally

Commit tracked source changes first. When preparing a new release, bump
`[workspace.package].version` in Cargo.toml, update Cargo.lock with Cargo, and commit
the version change. Never reuse a published version/tag for different source.

```powershell
# Run the project quality gates before committing/releasing.
cargo xtask ci
# Build only on this machine; does not upload, push tags or change the website.
powershell -File packaging/windows/build-desktop.ps1 -FontsDir ../craft-fonts
```

The wrapper always calls `package.ps1 -Arch x64 -Licensing`, using the existing
locked Rust build, static MSVC CRT, WiX MSI and application-version smoke test.
It refuses a dirty tracked checkout or the wrong font commit. Its output is:

```text
dist/desktop/<version>-<commit-prefix>/
  UbotCAD-windows-x64.msi
  UbotCAD-windows-x64-portable.zip
  SHA256SUMS.txt
  release.json
  release-notes.md
```

`release.json` records the exact source commit, version, file sizes and SHA-256.
The ZIP must contain `UbotCAD.exe` (Cargo's `cadcraft.exe`, renamed by `package.ps1`) and must not include `cadcraft-cli.exe`.
The bundle preparation script is also available separately for versioned MSI/ZIP
already produced by `package.ps1`; supply their exact source commit and version:

```powershell
powershell -File packaging/windows/prepare-desktop-release.ps1 `
  -PackageDir dist/release -Version <version> -SourceCommit <40-character-commit> `
  -OutputDir dist/desktop/<new-directory>
```

Do not use that separate preparation command to label unlicensed builds as licensed.
Prefer `build-desktop.ps1`, which builds with licensing itself.

With no signing certificate configured, the existing signing script leaves installers
unsigned and Windows may warn. Configure the company's own signing material through
the environment variables documented in `packaging/windows/sign.ps1` if available.
The scripts do not copy or require the former owner's certificate or private key.

If Windows blocks local `.ps1` execution, use `powershell -NoProfile
-ExecutionPolicy Bypass -File <script> ...` for the reviewed script in that one
process. There is no need to change the machine-wide execution policy.

Before distributing, install the MSI on a test machine, start UbotCAD, sign in with
PI ID, activate the device and verify editing and save. Check the portable ZIP too.
The packaging script's `--version` check does not replace this end-to-end check.

## Optional manual publication on GitLab

For the desktop update button and public feed, also see [UbotCAD updates](desktop-updates.md).

The prepared folder is sufficient to hand off or upload manually. To publish it
with the provided script, first validate its hashes offline:

```powershell
powershell -File packaging/windows/publish-desktop.ps1 `
  -ReleaseDir dist/desktop/<version>-<commit-prefix> -ValidateOnly
# Preview the proposed action without a token or network access:
powershell -File packaging/windows/publish-desktop.ps1 `
  -ReleaseDir dist/desktop/<version>-<commit-prefix> -WhatIf
```

Push the tested source commit to the company repository before publishing. Use a
GitLab personal/project access token with `api` scope and sufficient project rights
to upload packages and create a release/tag (including protected tag permissions).
Set `GITLAB_TOKEN` only in the local process environment using your normal secret
manager; do not put it in source, command history, or send it in chat.

```powershell
# GITLAB_TOKEN is already set in this terminal by your secret manager.
powershell -File packaging/windows/publish-desktop.ps1 `
  -ReleaseDir dist/desktop/<version>-<commit-prefix>
```

This uploads the five files to the project's Generic Package Registry and creates
the GitLab release `ubotcad-v<version>` with links to them. No web server SSH is used.
An existing tag must point to the bundle's exact source commit. The script refuses
existing releases and package files. If an upload stops part-way, inspect/remove
that unpublished package version in GitLab before retrying; it never overwrites it.
Publishing is a separate, explicit action; building never calls it.

For a private project, these downloads require GitLab access. They are suitable
for an internal handover, and do not automatically replace public customer downloads.
The existing UbotBuild website links still point to the old GitHub release; the
website maintainer must update them only after a public distribution location is
chosen and its files are available. No website or server changes are included here.

API references: [Generic packages](https://docs.gitlab.com/user/packages/generic_packages/),
[Releases](https://docs.gitlab.com/api/releases/), [Tags](https://docs.gitlab.com/api/tags/).

## Validation of the original handover (`b27d4f4`)

`cargo fetch --locked` successfully resolved the company-hosted account dependency
at the same exact commit as before. Locked manifest metadata and
`cargo fmt -p cadcraft -- --check` passed. All four PowerShell files passed syntax
parsing; `packaging/windows/tests/desktop-release.tests.ps1` passed 11 checks covering
bundle creation, offline preview, tampering, CLI exclusion and mocked GitLab
preflight failures. These tests use synthetic files and make no uploads.

On the preparation machine, `cargo xtask ci` stopped at `cargo fmt --all` with
Windows error 206 (command/filename too long), before clippy/tests/wasm ran.
The full Rust gate and an actual MSI build/install/sign-in were not verified by
this script handover. Run them in the developer's build environment before releasing.

## Company main integration (2026-11-02)

The integrated source preserves both parents, including the four fixes for dynamic
block clipboard data, image-name collisions, dynamic BSAVEAS metadata and deletion
of an inactive visibility state. It also carries the Windows-safe format check,
vendored-dependency layer checks and integration regressions verified in `0ec20d5`.

The company account dependency stays at `v0.4.2`, commit
`33eb78b0f6c22456909ac6de831bd319edacd12f`. The font checkout stays at
`b7dfde98c6d9d5db761c405732f9ef6d58bec192` in `lpcteam/craft-fonts`.
Validation after integration: `cargo fetch --locked`, all seven `cargo xtask ci`
gates (3,652 passing Rust tests, including licensing, plus the eleven WASM crates),
and all eleven desktop release-script checks passed. Release-script checks use
synthetic installers and mocked GitLab requests.
This source integration does not create a new installer or reuse the existing
`ubotcad-v0.10.0` tag. Bump the version and complete the build/install/sign-in checks
above when preparing the next desktop release.
