# Desktop release checklist

Run **Actions → Prepare desktop packages → Run workflow** on the ref to test. The workflow builds all five packages from one commit, runs the platform tests and uploads a single review artifact for 14 days. It has read-only repository permissions. It never tags a release, changes the stable channel or updates Homebrew.

1. Inspect `packages.json`. Match the source version to the intended release and check the commit. The Windows preview uses a separate .NET app. Keep its preview label.
2. Verify the universal app on Intel and Apple silicon and the existing Mac updater against the exact archive. The Mac installer expects only the Mac ZIP entry in `SHA256SUMS`. Keep each Ubuntu and Windows checksum beside its corresponding file.
3. Check installation on Ubuntu AMD64 and ARM64. Test X11 and Wayland separately. Check the per-user installer and portable EXE on Windows 11 x64 and ARM64. Only x64 has an automated desktop smoke test.
4. Before publishing, review signing and trust notices. The current Mac signature is ad hoc. Windows builds are unsigned. Never describe either as verified by a platform publisher.
5. When a release is approved, upload the individual files, preserve the previous stable downloads, and verify their hashes against the manifest. Update the version and checksums in the Homebrew tap, the README and website download links, schema, counts and release notes together. Keep prereleases out of the stable updater.

For local staging, download the named workflow artifacts into separate directories under `packages/` on Linux. Run `python3 tools/packages.py packages dist/review` with Python 3.11+ and dpkg-deb. Use an empty output directory.
