# UbotCAD updates

Windows x64 builds check the public company feed at startup and every four hours.
**Help → Check for Updates** and the button in **About UbotCAD** open the update
dialog. Checks run on a worker with a 15-second timeout and a 64 KiB body limit.
Failures never prevent opening or saving drawings. Manual checks show the result.

The dialog compares numeric stable versions, never offers a downgrade or prerelease,
and accepts only the complete `UbotCAD-windows-x64.msi` asset with size and SHA-256
metadata. **Download Update** opens the versioned company download in the system
browser. Users save drawings and run the MSI themselves; the app does not close or
replace an installation in the background. Other desktop architectures do not
advertise an x64 installer.

The feed is `https://ubotbuild.com/downloads/ubotcad/latest.json`. The website uses
the same contract. No GitLab token, PI token, user identity or drawing is sent.
The MSI URL is derived from the validated tag:

```text
https://ubotbuild.com/downloads/ubotcad/ubotcad-v<VERSION>/UbotCAD-windows-x64.msi
```

A feed with `{"product":"ubotcad","available":false}` means no company update
has been published. This is distinct from saying the installed version is current.
The website keeps its existing download links until a new public package is ready.

## Publishing a stable update

1. Bump the workspace version, commit and build the licensed MSI/ZIP using
   [the desktop release procedure](desktop-company-handover.md). Never reuse an
   existing release tag for another source commit.
2. Validate and publish the release to the company GitLab. Public client downloads
   must be mirrored to the company website; private GitLab package URLs are not
   used as executable links by the updater.
3. Generate the feed from the validated local release:

   ```powershell
   powershell -File packaging/windows/prepare-desktop-update.ps1 `
     -ReleaseDir dist/desktop/<version>-<commit> -OutputFile <new-output>/latest.json
   ```

4. Put MSI, ZIP and `SHA256SUMS.txt` under the public `ubotcad-v<VERSION>/`
   directory. Verify their downloads and checksums from an end-user connection.
   Only then atomically replace `latest.json`. Keep old version directories so
   clients that already saw a release can finish downloading it.

The helper validates hashes, licensing and stable version metadata and refuses
to overwrite an existing output. It neither uploads files nor announces a release
on its own. Its synthetic checks are in
`packaging/windows/tests/desktop-update.tests.ps1`.

## Web updates

The browser/PWA uses a separate shell control that checks `/cad/build-info.json`
on startup, every four hours and on demand. A content revision includes the HTML
shell and updater script, so it also detects shell-only changes. Users explicitly
choose **Update UbotCAD**; reloading goes through the existing unsaved-drawing
beforeunload guard. The website repository documents refreshing the shell and
publishing the persistent download feed.
