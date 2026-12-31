# Release FreeBoost

## Build prerequisites

Use 64-bit Windows with Node.js 26, stable Rust, Visual Studio Build Tools with Desktop development with C++, and
WebView2. See the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

Run `npm ci` and then `npm run tauri dev` for development. For a local installer build, fetch the Windows dependencies
with `cargo fetch --locked --target x86_64-pc-windows-msvc` from `src-tauri` first. From the repository root, run
`npm run tauri build -- --target x86_64-pc-windows-msvc -- --locked`. The build checks the shipped license notices.

## Publish a GitHub release

1. Set the same version in `package.json` and `src-tauri/Cargo.toml`. Update both lockfiles. Tauri reads the version
   from `package.json`.
2. Add a `## [X.Y.Z]` section to `CHANGELOG.md`. Put `<!-- lang:en -->` and `<!-- lang:pt-BR -->` on their own lines
   before the notes in each language. Use one plain-text bullet per line so the app can display the notes.
3. Set the repository secret `TAURI_SIGNING_PRIVATE_KEY` to the key that matches the public key in
   `src-tauri/tauri.conf.json`. Set `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` if the key has a password.
4. Push the `vX.Y.Z` tag with GitHub Actions enabled. For an existing tag, open **Actions → Release → Run workflow**
   and select the tag. The workflow runs CI, builds the Windows x64 NSIS installer, and uploads it, its `.sig`, and
   `latest.json` to a draft. Wait for the verification job to pass before publishing.
5. Review the draft and publish it as the latest stable release. The repository must be public for users to download
   the installer and use the app's updater. Signed draft assets are accessible to the workflow through GitHub's API.
6. Check that the release page, `releases/latest/download/latest.json`, and the installer URL listed in that JSON are
   accessible without a GitHub login. Use the [installer test guide](testing.md#freeboost-nsis-installer) to verify
   the app on a test Windows system. An end-to-end update needs an older compatible build with the same public key.
