# Releases that Kelvin installs by itself

## Threat model

**In scope: the network and the release.** Anyone on the network, a compromised mirror or redirect, and a tampered or old release (replay). The defence is the signature: `SHA256SUMS` must carry a valid Ed25519 signature of the key that is compiled into Kelvin, the archive must match its line in that list, the package must say the version of the release and that version must be newer than every version in the install folder, the download goes over HTTPS to GitHub's hosts only (checked at every redirect hop, also for the release information), and on macOS the app must pass `codesign` for team `DV6NC6KRYL`. A download is renamed to the name that the installer trusts only after its hash matched, and it is copied into a private folder and hashed again while it is copied; Kelvin unpacks that copy and never the file that was checked.

**In scope: accidents.** A crash, power loss, two Kelvin processes, a full disk, an install folder that is not what Kelvin expects and files of the user's in an install folder. The updater must never lose a user's file and never leave the user without a working Kelvin. On Windows and Linux it does that by never touching a version that exists: a new version is unpacked into its own folder next to the old ones and the old ones are only deleted later, after a newer one has opened, and only when they still match their file list. On macOS it does that by moving the old app to a folder of its own and never deleting it until the next update, and then only when its code signature still holds.

**Out of scope: a local attacker of the same user.** Someone who can already write to the install folder can edit the program directly. Like Sparkle and Squirrel, the updater does not defend against that, and it does not claim to.

From 0.2.1 on, Kelvin downloads, checks and installs updates (`crates/engine/src/update/`, the launcher in `crates/launcher/`). A release works for it when it has these assets:

| Asset | What Kelvin does with it |
| --- | --- |
| `Kelvin-macos-arm64.dmg` | Mounts it, copies `Kelvin.app`, requires a valid signature of team `DV6NC6KRYL`. |
| `Kelvin-windows-x64.zip` | Unpacks it with the system `tar.exe`. It holds the same files as `Kelvin-windows-x64.exe`, which people download and run. The exe is LZMA, because its own extractor has no Deflate; the zip is Deflate, because `tar.exe` on Windows Server 2022 has no LZMA. Copies up to 0.2.8 still take the exe, so keep both; where `tar.exe` has no LZMA, those copies cannot update by themselves and need one download by hand. |
| `Kelvin-linux-x86_64.tar.xz` | Unpacks it with `tar -xJf`. |
| `SHA256SUMS` | One line per archive, as `shasum -a 256` writes it. |
| `SHA256SUMS.sig` | The Ed25519 signature of `SHA256SUMS`, 64 bytes as 128 hex characters and a newline. |

A release without `SHA256SUMS.sig` is not installed by Kelvin; the card says so and opens the release page. The tag must be `v<version>` with three plain numbers and an optional `-preview` part (`v0.2.1`, `v0.3.0-rc.1`; no `+build` text), and the package must say the same version (`app-<version>/VERSION` on Windows and Linux, written by `xtask package`; `CFBundleShortVersionString` on macOS), or Kelvin deletes the download.

## The Linux AppImage

`xtask package` writes `Kelvin-linux-x86_64.AppImage` beside the staged install folder, from the same files as the archive, with the official `appimagetool` and the static type 2 runtime (both pinned by version and SHA-256 in `xtask/src/package/appimage.rs`; no FUSE 2). It needs the glibc of the build machine or a later one: `tools/release/linux.sh` builds on Ubuntu 22.04, so glibc 2.35.

The first argument decides which program runs: none, an option, or a path (it has a `/` or a `.`) starts the window; a bare word (`mcp`, `pcb`, `sch`, ...) and `--version`, `--help`, `-h` go to the command line. Agent registrations name the AppImage file, so they keep working while it stays in one place.

The update card shows the first sentence of the first two lines under `## release notes` in the release text, so put the two notes that matter most first.

An AppImage is one read-only file and Kelvin does not replace it. The update card and `kelvin update` say that a new version exists and open or print the release page; the user downloads the new file.

The AppImage is not an asset that the updater reads. `package-check --archives` wants one line in `SHA256SUMS` for each name in `PACKAGES` (`xtask/src/readme_claims.rs`): to sign its checksum with a release, add it there and to the release documents of that release.

## The install folder on Windows and Linux

```
Kelvin/
  Kelvin.exe       (Linux: kelvin)   the launcher: the only thing a shortcut points to
  kelvin-cli.exe   (Linux: kelvin-cli) the same for the command line
  state/           locks, markers, downloads, notes: it belongs to the install
  app-0.2.1/       one folder per version: bin/kelvin-app, bin/kelvin, VERSION, KELVIN-PACKAGE, KELVIN-FILES, share/...
  app-0.2.2/
```

Every `app-<version>` folder holds `KELVIN-PACKAGE` (the line `dev.kelvin.Kelvin`), `VERSION` and `KELVIN-FILES`. The file list names every folder and, for every file, its size and its SHA-256 (`kelvin-files 2`, tab separated, `/` as separator). `xtask package` writes the launchers and the list, `xtask package-check` verifies them on the extracted archive that ships. Nothing outside `state/` and the version folders is Kelvin's to change, and nothing in a version folder is changed after it was unpacked.

**The launcher** (`crates/launcher`, standard library only) lists the `app-<version>` folders and starts the newest one that is not marked bad. A folder counts only when it is complete: its `VERSION` names the folder's own version, and `KELVIN-PACKAGE`, `KELVIN-FILES`, `bin/kelvin-app` and `bin/kelvin` are plain files. Anything else is not a version, and a start that fails walks on to the next older one that is.

The launcher keeps its records in `state/marks/<version>.<kind>` as plain files. A marker that cannot be read, or is not a plain file, makes the version unusable and not bad: the launcher starts an older one and touches nothing. A version that nobody has opened yet is *pending*. The launcher starts it with `KELVIN_UPDATE_LAUNCH=<version>` and watches it, but only the app knows whether it is a start for a window, so the app says it:

- `<version>.window` is written when a desktop start begins. Starts for `--version`, a scene or snapshot, a script, the calculator or the drawing sheet write nothing.
- `<version>.ok` is written by the first frame of the desktop window. It confirms the version.
- `<version>.forwarded` is written when the start was handed to a copy of Kelvin that is already open (the single-instance check). That copy is not the pending version, so the launcher does not judge the pending version at all.

The launcher removes `window` and `forwarded` before every watched start. Then it reads the outcome: `ok` confirms. `forwarded` ends the watch without a verdict. A pending version that is still running after two minutes stays pending and is judged again at the next start. A start that exits without a `window` marker is not a desktop start, and its exit code is the launcher's. A start that wrote `window` and ended without `ok`, or that was killed or crashed, did not open: the launcher tries to write `bad` and starts the version before it. If it cannot write `bad`, it starts the older version anyway, and says so in `state/launcher.log`. A failed spawn, an environment error or a copy that cannot be watched is not the version's fault and writes nothing. The only runnable version is never marked bad. Whether another copy of Kelvin is open plays no part in these verdicts. Rollback is only "start the previous folder": no file of a running version is moved, renamed or overwritten, so there is no state to repair after a crash.

The command line launcher walks the same list: it takes the presence lock of the newest known-good version, and when it cannot (or cannot start that version) it tries the next one. The command line program takes its own presence lock too, so a cleanup cannot remove a version while any program of it runs, whichever way it was started. One exception: `kelvin update` takes no presence lock (on macOS its install step asks whether another copy holds the lock beside the bundle, and the `--swap` helper needs that lock exclusively). On Linux a cleanup by another copy can therefore retire the folder that a running `kelvin update` was started from, when two newer confirmed versions exist; the update finishes from memory and no user file is touched. On Windows the rename fails while the program runs, and the folder is kept.

Agent registrations name the command line launcher, not the program of one version: `kelvin ax setup --install` and **Connect agents** write `kelvin-cli` (Windows: `kelvin-cli.exe`) from the install folder when they run from an installed package, so a client keeps working after a cleanup retires that version's folder. On macOS the program inside the bundle keeps its path across updates and is written as it is.

The launcher itself is not replaced by an update. It changes only when it must, and then by hand (the release notes say so); its protocol (`state/` markers and two environment variables) stays compatible.

A launcher of 0.2.0 or 0.2.1 lets a bad mark win over an ok mark. A newer app removes the bad mark and the refusal when it writes ok, so those launchers read only ok; the one case left is such a launcher marking a version bad after another copy of it already wrote ok, which stays bad until the launcher files are replaced by hand.

## How an update is installed on Windows and Linux

1. The running Kelvin downloads the three files into `state/<version>/`, checks the signature, renames the download to its trusted name only when the hash matched, copies it into a private folder `stage-<id>` while hashing the copy, unpacks that copy with limits (a deadline, a cap on the listing and on the unpacked bytes), requires `Kelvin/app-<version>` with no links, checks that the files equal the list inside it and that the package says the release's version, syncs every file and folder, and moves the unpacked version to `state/<version>/unit`. The archive is deleted.
2. At "Restart now" or at a quit that the user has agreed to, Kelvin takes the state lock and checks again, under the lock, that the release is newer than every `app-*` folder and than the running version and that the version was not found bad. It writes the pending marker, renames `state/<version>/unit` to `app-<version>` (one rename, same volume), syncs the install folder and deletes the rest of the download. On "Restart now" it then starts the launcher with `KELVIN_UPDATE_AFTER=<running version>`; the launcher waits until no copy of that version runs and starts the new one. A plain quit installs the folder and starts nothing; the next start of the launcher picks it up.
3. A crash between the steps leaves either nothing, a pending marker without a folder (ignored, removed by the next cleanup), or an installed version that has not opened yet (judged at the next start).
4. Cleanup runs on `kelvin update` and in the background of the app. Under the state lock it keeps the running version, the newest older version that is known good, a version with an unreadable record and everything newer. It deletes another version in four steps: it takes the exclusive presence lock `running-<version>` (any copy of that version that runs holds it shared, so a running version is never touched) and keeps it to the end; it renames `app-<version>` to `state/retired-<id>/unit` and writes `state/retired-<id>/from`, a record of the owner (`kelvin-retired 1`, the version, the id); it checks the moved files against the file list in type, size and digest, so a file that was added at any time before the move is seen; and only when nothing differs does it delete the folder. A folder with a file of the user's, a changed file or a file list that cannot be read is moved back to `app-<version>`, stays, and Kelvin says so once (`state/kept-<version>`; one note is shown at each start). If it cannot be moved back, it stays in `retired-<id>/unit` and the note names that folder. A cleanup that stopped half way is finished the same way at the next run, but only for a `retired-<id>` folder whose `from` record names its own id and a valid version and which holds nothing else. Nothing is ever deleted because of its name. Python's compiled files in a `__pycache__` folder that Kelvin did not list are the one exception to the file list check. Markers for versions that are gone, and downloads of versions that are not newer than the running one, are removed too.

Two copies that install at the same time, with any cache variables, meet in the same `state/lock`. The downloads, the markers and the locks are in the install, so no environment variable splits them.

## How an update is installed on macOS

macOS follows Sparkle: the new app replaces the old one in one step and nothing tries to undo it. There is no rollback helper, no supervision of the first start and no state to repair afterwards.

1. Kelvin downloads and checks the disk image (signature of `SHA256SUMS`, hash of the image, a read-only mount to check the version and the signature) and keeps it in `~/Library/Caches/kelvin/updates/<hash of the bundle path>/<version>`. It then copies the app out of the image into `unit` in that folder, syncs it and writes `staged-from` with the hash of the image, all while Kelvin is open. If that fails, for example on a full disk, the update is still ready and step 3 unpacks the image.
2. At "Restart now" Kelvin writes one request record there and starts the helper, `kelvin update --swap <id>`, a copy of the command line program that reads the record it was started for and only that record. Kelvin does not start a helper while another request is young or an earlier stage is waiting to be repaired.
3. The helper takes the exclusive lock `.<name>.lock` beside the bundle. Every Kelvin window and every `kelvin` command except `kelvin mcp` that can write beside the bundle holds that file shared while it runs, so the helper waits until all of them have ended. An agent keeps `kelvin mcp` open for days without using it, so a session holds nothing: it keeps running from the old bundle, and the next session starts the new one. The file lives in the folder that the swap needs to write to, so it is the same for every user of the Mac. A copy started by a user who cannot write there (a standard user with Kelvin in `/Applications`) takes no lock: it does not hold up an update and the update does not see it. The exchange is still one atomic step, and that copy keeps running from the old bundle, which moves whole to the previous folder. Under the lock the helper checks that the installed app is still exactly the version the request was made for and that the release is newer, checks the signature of `SHA256SUMS` again and moves the app that was unpacked early into `.<name>-update-<id>` beside the bundle. If there is no such app, it is on another volume or it fails a check, the helper copies the verified image there instead, mounts that copy and copies the app out. It requires `codesign --verify --deep --strict` and team `DV6NC6KRYL` on the staged bundle, syncs it to disk, runs the staged `kelvin version` and `kelvin-app --version`, checks the installed version once more and exchanges the two bundles with one `renamex_np(RENAME_SWAP)`. A volume that cannot do that stops the install and changes nothing.
4. The old app is now in the stage folder. The helper moves it to `~/Library/Application Support/Kelvin/previous/Kelvin-<old version>.app` and deletes the stage. Before that it looks at the older apps in that folder: it deletes one only when `codesign --verify --deep --strict` passes on it, so a file that the user added (which breaks the seal) keeps it. The previous version stays until the next successful update.
5. The helper starts the new app on a restart, and deletes the download and the request. When an update that the user asked for with "Restart now" stops at any step, the helper starts the installed app again and writes the reason to `stopped.txt` beside the request. The app shows that reason once.

If the new version never starts, the user opens the previous version from `~/Library/Application Support/Kelvin/previous`; the update card names the folder. Nothing in Kelvin does that for them, and Kelvin does not install the same release again by itself: a release whose own programs stop at once is refused, which is remembered, and a fault of this computer (a full disk, a program that cannot be started, a folder that cannot be written) is not held against the release. An interrupted install is repaired at the next start of Kelvin: if the old app is still installed the stage is deleted, and if the new app is installed and the old one is still in the stage, the old one is moved to the previous folder. A state that is neither of those is left alone and written to `helper.log`.

## Limits

- On macOS nothing watches the first start of the new app. `kelvin-app --version` and `kelvin version` of the new bundle have run before the install is final, but a window that fails later is left to the user, who has the previous version in `~/Library/Application Support/Kelvin/previous`.
- On macOS an update waits for every other Kelvin window and running `kelvin` command that can write beside the bundle to end. `kelvin mcp` is not waited for, except a session of 0.3.0 or older. A copy run by a user without write access there is not waited for. "Restart now" and `kelvin update --install` look for these first and change nothing while there is one. The helper gives up after a minute, opens Kelvin again and says why.
- On Windows and Linux the launcher is not updated by the updater. A release that needs a new launcher says so, and the person replaces the two launcher files by hand.
- A user who edits a file inside an `app-<version>` folder keeps the folder (and a note) when it is old; nothing is deleted on a guess.
- A copy of Kelvin that cannot create `state/running-<version>` (a read-only install) runs without the lock and is told so on the console; such an install cannot update itself either. A command line run that cannot take its lock stops with an error.
- A version marked bad on Windows or Linux, or refused on macOS, is never installed again on that computer, also when the cause was the computer (a graphics driver that crashed at the watched first start). There is no "try again" button yet: the person deletes `state/marks/<version>.bad` in the install folder, or its line in `refused.txt` in `~/Library/Caches/kelvin/updates/<hash of the bundle path>/` on macOS, and Kelvin offers the version again.
- Updating a copy of 0.2.0 is not supported: 0.2.0 has no launcher and no `app-<version>` folders, so the first automatic update starts from 0.2.1 and later.
- The updater has not been tested against a power cut on real hardware. Every step is synced to disk before the next one, and the crash points are tested by stopping the process.

## Release checklist

Publish with `python3 tools/release/publish.py <version>`. It refuses until the draft's packages have passed on Windows, macOS and Linux (AGENTS.md, "Before a release").

Run these with the release, not before. They need the signed and notarized packages, so no lane runs them.

- [ ] macOS: install the notarized `Kelvin-macos-arm64.dmg` of the release before this one, download it through a browser so that it carries the quarantine flag, move it to `/Applications`, publish the new release to a test channel (`KELVIN_UPDATE_SOURCE` with the real signed files and `KELVIN_ALLOW_UPDATE_SOURCE=1`), press "Restart now", and check that `codesign --verify --deep --strict` and `spctl -a -vv` accept the new app, that the old app is in `~/Library/Application Support/Kelvin/previous`, and that the new app opens.
- [ ] macOS: the workflow "Mac update with an agent connected" passed on the release commit. It updates a private copy to the newest signed release while three `kelvin mcp` sessions are open. Run `tools/release/mac_update_with_agent.py` once more with the new release in the folder.
- [ ] Windows: the workflow "Windows Bots window" passed on the draft release for every agent program. It opens the packaged app on a real desktop, switches between windows and fails when a console window appears.
- [ ] Windows, Linux and macOS: start the packaged release from the desktop (not with `--scene` or `--snap`) and check that `state/marks/<version>.ok` appears (`state/` in the install folder on Windows and Linux; on macOS the app only has to open). This is the production first-frame acknowledgement. `crates/app/tests/desktop_ack.rs` (`a_desktop_start_that_the_launcher_watches_writes_its_window_mark_and_is_confirmed_by_the_first_frame_of_its_window`, `#[ignore]`, run with `cargo test -p kelvin-app --test desktop_ack -- --ignored`) runs the unpacked production program that way on Windows and Linux. It ran in the Windows session of the PC on 2026-12-19, and the Linux release script runs the same start under `xvfb-run`; neither has run against a published package.
- [ ] Windows and Linux: run `tools/release/windows.sh` and `tools/release/linux.sh` and read that `package-check` passed on the extracted archive that ships, with `state/` empty, and that the production start step wrote `state/marks/<version>.ok`.
- [ ] Windows: on a real desktop, start the packaged release with an empty settings folder (a fresh user) and check that `state/marks/<version>.ok` appears within a few seconds. In the service session of the build PC such a first start stayed idle for four minutes without drawing its first frame, while a second start with the same settings drew in one second; the release script therefore warms the settings up with one start before it judges the next. The cause (review of 2026-12-19): with empty settings the first-run screen plays the intro film, a native video surface. The CPU renderer cannot paint a frame that holds one, so the first frame waits for the GPU window, and in a session where `DCompositionCreateDevice2` is denied it never comes. The second start has no intro and the CPU paints it. A fresh user on a machine that denies the GPU window (some remote desktop and broken-driver setups) sees a window that never draws. This item is the only check that covers the intro path: the release script judges a second start, which skips the intro by construction. The launcher leaves a version that is still running after two minutes pending, so a slow first start is judged again at the next start; it marks the version bad only when the user closes a window that never drew.
- [ ] Sign `SHA256SUMS` and verify the signature with a second program (below).
- [ ] If the release changes the launcher protocol or the launcher itself, say so in the release notes: the person replaces the two launcher files by hand.

## Sign `SHA256SUMS`

The private key is the vault entry `KELVIN_UPDATE_SIGNING_KEY` (a 32-byte seed as 64 hex characters). The public key is compiled into Kelvin as `PUBLIC_KEY` in `crates/engine/src/update/trust.rs`. The signing step refuses a seed whose public key is not that one.

Run it on the MacBook after `SHA256SUMS` is written, with a line for `Kelvin-windows-x64.zip` too: the Windows updater refuses a release without it (the release script already builds `xtask`), and upload the two files together with the packages:

```sh
cd ~/kelvin-build/release-<version>
KELVIN_UPDATE_SIGNING_KEY=$(envsync get KELVIN_UPDATE_SIGNING_KEY) ~/kelvin-build/target-install/release/xtask sign-update SHA256SUMS
cat SHA256SUMS.sig
```

Check the signature with a second program before uploading (Homebrew's `openssl`; the macOS `/usr/bin/openssl` cannot verify Ed25519):

```sh
(printf '\x30\x2a\x30\x05\x06\x03\x2b\x65\x70\x03\x21\x00'; printf '%s' b02910e854247bc4f03bff3b89c7d3badef37402326c8836818777f56233f670 | xxd -r -p) | openssl pkey -pubin -inform DER -out update-key.pem
tr -d '\n' < SHA256SUMS.sig | xxd -r -p > SHA256SUMS.sig.bin
openssl pkeyutl -verify -pubin -inkey update-key.pem -rawin -in SHA256SUMS -sigfile SHA256SUMS.sig.bin
```

It must print `Signature Verified Successfully`. Delete `update-key.pem` and `SHA256SUMS.sig.bin` after.

Never print the seed, never write it to a file, never pass it on a command line.

Planned rotation: generate a new pair (`openssl genpkey -algorithm ED25519`), put the new public key into `PUBLIC_KEY`, and sign that one release with the old seed. The signing step refuses a seed that does not match `PUBLIC_KEY`, so build `xtask` from the commit before the `PUBLIC_KEY` change for that one signature. Copies of 0.2.x trust the old key and install the rotation release; it carries the new key, and every later release is signed with the new seed (keep the old vault entry until the rotation release is out, then replace it).

A copy that does not check between the rotation release and the next one sees only a release signed by the new key, refuses it (the notice says that the signature does not match), and stays on its version. It cannot catch up by itself. So the rotation release is announced on the release page and in its notes as the one to take, stays the newest release for as long as the people who update rarely need to reach it (two weeks), and the release after it says "download this one by hand" if someone missed it. A copy that missed the transition replaces itself from the release page once; after that it trusts the new key.

Lost or leaked seed: the old key cannot sign safely any more, and a copy that trusts only the old key refuses a release that the new key signed. Publish the new version with the new `PUBLIC_KEY`, mark the release page "download this one by hand", and tell people to replace their copy from the release page. Do not try to push it through the updater.

## Try an update without publishing

Debug builds read a folder instead of GitHub when `KELVIN_UPDATE_SOURCE=<folder>` is set. The folder holds `release.json` (GitHub's reply: `tag_name`, `html_url`, `body`), the packages, `SHA256SUMS` and `SHA256SUMS.sig`. `KELVIN_UPDATE_PUBLIC_KEY=<hex>` names the key that signed it and `KELVIN_UPDATE_RUNNING_VERSION` the version to compare against. All three are ignored without the folder, and a release build refuses the folder unless `KELVIN_ALLOW_UPDATE_SOURCE=1` is set too.

```sh
kelvin update --check            # is there a newer release
kelvin update                    # download and check it
kelvin update --install --relaunch   # install the new version beside this one and start it
```
