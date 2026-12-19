# Releasing

`scripts/build-app.sh` builds locked release binaries, assembles `target/SpaceFred.app`, and applies
hardened-runtime Developer ID signing (unless `SPACEMAN_RELEASE_UNSIGNED=1` is set for CI), but a
local source build is not a release artifact until notarized, stapled, and verified.

## Direct Distribution

Spaceman distributes outside the Mac App Store as `anomaly.spaceman`, signed with Anomaly's
Developer ID (team `5NZ4Q7NXJ4`) and notarized for Gatekeeper (builds through `0.3.0` used
`com.kitlangton.spaceman`, so upgrading across `0.3.0` preserves config/state paths while prompting
once for Accessibility under the new identity):

```text
Release workflow (GitHub Actions)              installed Spaceman (src/updater.rs)
build -> sign + notarize -> verify -> publish -> manifest -> zip -> SHA-256 + Developer ID -> Install & restart
         (Apple keys from AWS)        anoma.ly/release/spaceman

scripts/release-app.sh (release Mac, for Sparkle builds <= 0.3.2)
download zip -> validate -> Sparkle appcast -> R2 (spaceman-releases)
```

### 1. The Release workflow

[`.github/workflows/release.yml`](../.github/workflows/release.yml) runs on `dev` (`.github/`
changes require CODEOWNERS review; jobs holding secrets or OIDC tokens execute only
`.github/release/` scripts on digest-verified artifacts):

| Channel | Publishes |
| --- | --- |
| `check` | Dry-run build, sign, notarize, verify, and temporary `v0.0.0-test-<run>` tag check. |
| `dev` (pushes touching code, or dispatch) | `0.0.0-dev-<run>` on `https://anoma.ly/release/spaceman/desktop/dev.json`. |
| `stable` (dispatch) | `Cargo.toml` version on `stable.json`, Homebrew tap (`anomalyco/tap/spaceman`), and `v<version>` tag (requires `changelog/<version>.md` and no existing tag). |

Workflow jobs:

- **build-macos** (`macos-26`, no secrets): runs `SPACEMAN_RELEASE_UNSIGNED=1 scripts/build-app.sh`
  with `SPACEMAN_RELEASE_CHANNEL` and `SPACEMAN_RELEASE_VERSION` (stamping `SPACEMAN_RELEASE_BUILD=1`
  so the in-app updater activates; source builds leave it off) and uploads `SHA256SUMS`.
- **sign-macos** (`release` environment): assumes `role/github/spaceman-release` via OIDC, fetches
  `shared/APPLE_SIGNING_CERTIFICATE` and `shared/APPLE_NOTARY_KEY` from AWS Secrets Manager, signs
  every Mach-O inside-out, notarizes, staples, and emits `Spaceman-<version>-macos-arm64.zip` +
  `.sha256`.
- **verify-macos** (no secrets): runs `scripts/validate-release.sh`, verifies team ID, designated
  requirement, Gatekeeper `Notarized Developer ID`, and the signed CLI.
- **publish** & **tag** (`release` environment): uploads `macos-arm64` (`Spaceman.zip`), verifies
  served bytes, and tags `v<version>`.
- **homebrew-stage**, **homebrew**, & **record-brew** (`stable` only): renders
  `packaging/homebrew/spaceman.rb` via `scripts/release-homebrew.sh`, runs `brew style` and
  `brew audit --cask --strict --online`, pushes `Casks/spaceman.rb` to `anomalyco/homebrew-tap`, and
  records the `brew` distribution on `anoma.ly/release`.

### 2. In-app updates

Release builds poll `https://anoma.ly/release/spaceman/desktop/<channel>.json` 10 s after launch,
hourly (`15 min` on `dev`), and on `Check for Updates...` using `If-None-Match` ETags (`update_channel`
is `"stable"` or `"dev"`). When the manifest differs from the running build's stamped version or
`updates/installed.json` digest (cross-channel releases prompt `Switch to Dev` / `Switch to Stable`
first; read-only/translocated installs offer `Download` instead), Spaceman downloads `files/` (up to
256 MiB, `Range` resumable, no redirects), checks SHA-256, unpacks `.Spaceman-update-<version>-<sha>`,
and verifies `codesign --verify --deep --strict` against `app/update-requirement.txt`
(`anomaly.spaceman`, `TeamIdentifier=5NZ4Q7NXJ4`) before reading `Info.plist`.

Choosing `Install & restart` or quitting restores all parked windows first (cancelling after 45 s on
`Install & restart` if restoration cannot finish), re-verifies the staged bundle, atomically swaps
via `renamex_np(RENAME_SWAP)`, relaunches on `Install & restart`, and cleans up the old bundle on
the next launch.

### 3. Legacy Sparkle appcast

Builds `<= 0.3.2` read `SUFeedURL` on R2 (`spaceman-releases`), so keep `SU*` keys in
`app/Info.plist` and publish each stable release from a logged-in terminal on the release Mac:

```sh
./scripts/release-app.sh          # download published zip, validate, sign local appcast
./scripts/release-app.sh publish  # upload zip, sha256, latest alias, and appcast.xml to R2
```

Before dispatching `stable`, bump `Cargo.toml`/`Cargo.lock` and `app/Info.plist`
(`CFBundleShortVersionString` and `CFBundleVersion`), add `changelog/<version>.md` (`date`/`summary`
frontmatter, then `## Major`, `## Improvements`, `## Fixes`), and update versioned website and agent metadata
(`website/src/release.ts`, `website/public/llms.txt`, `website/public/llms-full.txt`, and
`skills/spaceman-setup/SKILL.md`), then deploy `website/` by fast-forwarding `production` to `dev`
after publication. Never
reuse version numbers.

## Source Build

```sh
SPACEMAN_CODESIGN_IDENTITY="Developer ID Application: Example (TEAMID)" \
  ./scripts/build-app.sh
codesign --verify --deep --strict target/SpaceFred.app
```

Do not publish `target/SpaceFred.app` as a release based only on those commands.

## Remaining Qualification Gaps

- Decide and validate supported architectures, including universal packaging if promised.
- Validate the declared minimum macOS version and a current macOS version.
- Test first install, Accessibility onboarding, launch-at-login registration and relaunch, shortcuts,
  displays, upgrade, crash recovery, pause/quit restoration, and uninstall on a clean machine.
- Add and verify a concise product demo.
- Recheck the private `_AXUIElementGetWindow` risk and state clearly that the Mac App Store is not
  supported.
- Review `SECURITY.md`, `CONTRIBUTING.md`, license, version, changelog/release notes, and support policy
  before broadening the public preview.

## Release Rules

1. Release from a clean, reviewed commit after `scripts/check` and isolated live harnesses pass
   ([Development](development.md)); track open preview qualification gaps in
   [Known Limitations](limitations.md).
2. Build once, sign, notarize, and distribute that exact artifact, verifying signature, stapled
   ticket, architecture, minimum OS, archive contents, and SHA-256 (`scripts/validate-release.sh`).
3. Validate clean-machine install, recovery, and uninstall on a supported Mac before broadening
   compatibility claims.
4. Keep source-build Developer ID requirements clearly separated from notarized release downloads,
   and never instruct users to disable SIP or delete `parked-windows.json` before restoration.