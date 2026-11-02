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

From 0.10.2 the feed is `https://ubotbuild.com/downloads/ubotcad/latest.signed.json`. The website uses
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

## Ed25519 signing and migration (0.10.2)

The update client and website pin public key `ubotcad-ed25519-2026-01`.
Public SPKI SHA-256: `101c6b0ee2d75926c423827987e6d53564184c2049d7e68d763afc92662d49e2`.
The private key stays in the operator's protected file/secret store, never in source,
installers, logs or the public download directory. This key authenticates metadata;
it is separate from Windows Authenticode signing and PI licensing.

`latest.signed.json` is one bounded JSON envelope with `schema: ubotcad-update-v1`,
`key_id`, standard padded base64 `payload` and `signature`. The payload is the exact
UTF-8 bytes of legacy `latest.json` (maximum 40,000 bytes). Sign the bytes
`UbotCAD update manifest v1\n` followed by that payload with pure Ed25519.
The envelope is limited to 65,536 bytes. Verify before decoding/parsing release
fields; reject unknown keys, invalid signatures, unsigned input, malformed UTF-8,
404s and unsupported browser crypto. Never fall back to unsigned metadata.

The offline Rust tool is `cargo run -p cadcraft --bin ubotcad-sign-update --
KEY_FILE INPUT_JSON NEW_OUTPUT_JSON`. It refuses a key that differs from the pinned
public key or an existing output. The release helper now requires SigningKeyFile;
SigningTool can point to a trusted locally built ubotcad-sign-update executable
to reuse the release build without compiling a separate dev profile.
LegacyOnly is explicit migration/test tooling and does not create a signed feed.
The signing executable is not included in the MSI or portable ZIP.

Publish versioned packages first, verify public hashes, then publish the signed
envelope and legacy feed. Preserve `latest.json` for 0.10.1 clients. Bootstrap an
existing release by signing its exact existing feed; no MSI change is required for
that server step. Deploy the signed feed before the new web build. Versions before
0.10.2 do not verify signatures and require the new installer once. Do not reuse
0.10.1 packages or tags as 0.10.2.

The updater still opens the installer URL in a browser; it does not download,
hash-check or auto-install the file itself. The server publication procedure must
verify actual MSI/ZIP hashes. The signature authenticates the announced hashes,
not a file a user later obtains through a separate browser download.

A valid signature does not guarantee feed freshness: clients compare against their
installed version and do not downgrade, but do not enforce an expiry or a remote
monotonic sequence. Key rotation requires first distributing a client that trusts
the replacement key, signed using the previously trusted key; never trust a public
key supplied by the update response itself.

## PI sign-in repair (0.10.3)

The production issuer is `https://platform.pih.vn`. The previous host
`https://pi-platform.tekshot.vn` serves discovery with the canonical issuer above;
strict issuer matching therefore aborted sign-in before handing off to the browser.
0.10.3 uses the canonical issuer and retains issuer, callback-state, PKCE, token and
lease validation. The desktop client stays `ubotcad-desktop` with its own secure
credential store; it does not read or copy the website session cookies.

Sign in from Help > Account once. An existing PI session in the system browser can
be reused during initial authorization, which does not force prompt=login. A
UbotBuild/ERPCons web session alone is not a desktop device lease: select the correct
organisation and verify that the account has UbotCAD desktop entitlement. No local
licence check is bypassed. The Account dialog shows progress and distinguishes a
provider issuer mismatch from browser-opening failures.

For a read-only production discovery diagnostic, run the ignored
`licence::tests::production_discovery_reaches_browser_without_credentials` test
explicitly with licensing enabled. It stops at browser handoff, uses temporary
state and an in-memory secret store, and never requests user credentials.

## Visible account connection and browser SSO (0.10.4)

Licensed builds keep Sign in / Account in the title row, including when Quick
Access is hidden. Connecting displays progress; Cancel sign-in stops the browser
wait without signing out a previously authenticated account. The drawing is not
changed by account commands `ui.account`, `ui.account.signin`, `ui.account.cancel`.

On the first normal launch after installing this feature, the native host records
`account-connect-attempted-v1` under the existing app settings directory, then waits
until account reload/refresh finishes. Guests begin browser authorization once;
restored signed-in users keep their session. Cancellation, failure, sign-out and
subsequent starts do not repeat the automatic attempt. Read/write errors disable
automatic connection while keeping manual Sign in available. Sample, control and
safe-mode starts suppress this automatic behaviour.

The Windows MSI registers `ubotcad://connect`. Its command is a quoted executable
path plus the fixed `--connect` argument; it does not interpolate the URI, tokens,
account IDs, drawing paths or arbitrary flags. A website link opens a UbotCAD
window and explicitly requests connection. An existing signed-in account is shown
without requesting authorization again. Browser policy may ask to open the app;
a PI session may still require account/organisation consent or sign-in if expired.
The portable ZIP does not register this protocol. It requires the 0.10.4 MSI.

UbotBuild's Windows signed-in download page exposes Open UbotCAD alongside its
download. The link carries no session cookies, access/refresh tokens or credentials.
PI continues to decide identity, organisation and device rights via PKCE. Multiple
UbotCAD windows remain possible, as with the existing drawing file associations.

## Browser handoff page (0.10.5)

The native callback now shows a Vietnamese handoff page instead of an empty body.
It acknowledges receipt only: token validation and device activation still finish
inside UbotCAD. The success callback tries to close its tab after a short delay;
browser restrictions can refuse this, so a close button and Ctrl+W instructions
stay visible. Error callbacks stay open. A small embedded browser script performs
only tab closing and removal of callback query parameters from browser history;
it never reads or sends credentials, launches another app or relaxes validation.
This user-requested browser handoff is served by the Rust native host; no shared
ERPCons account library or PI server change is needed.
