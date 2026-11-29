#!/usr/bin/env python3
"""Offline tests for release validation and standalone/native archive contents."""

from __future__ import annotations

import hashlib
import tarfile
import tempfile
import tomllib
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

from package_desktop import ARCHITECTURES, package
from package_server import package as package_server
from package_tui import verify
from prepare_release import (
    GTK_ARCHITECTURES,
    NATIVE_TARGETS,
    PACKAGES,
    collect,
    validate_tag,
    validate_versions,
)


class ReleaseTests(unittest.TestCase):
    """Publishing must never receive an incomplete or mislabeled asset set."""

    def setUp(self) -> None:
        # unittest owns the context until test cleanup, rather than setUp return.
        # pylint: disable-next=consider-using-with
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))

    def artifacts(self) -> Path:
        """Create synthetic artifacts; no network, real notes, or compiled code."""
        source = self.root / "artifacts"
        for index, name in enumerate(PACKAGES):
            folder = source / str(index)
            folder.mkdir(parents=True)
            data = f"synthetic package {index}".encode()
            (folder / name).write_bytes(data)
            digest = hashlib.sha256(data).hexdigest()
            (folder / f"{name}.sha256").write_text(
                f"{digest}  {name}\n", encoding="utf-8"
            )
        return source

    def test_tag_must_match_workspace_version(self) -> None:
        """Stable and prerelease tags must match exactly; no shell evaluation."""
        manifest = self.root / "Cargo.toml"
        for version in ("1.2.3", "1.2.3-rc.1"):
            manifest.write_text(
                f'[workspace.package]\nversion = "{version}"\n', encoding="utf-8"
            )
            validate_tag(f"v{version}", manifest)
            for wrong in ("v9.0.0", version, "v$(touch unwanted)"):
                with self.assertRaises(ValueError):
                    validate_tag(wrong, manifest)

    def test_ios_release_is_required_and_versions_match(self) -> None:
        """The release must build iOS and present the same public version."""
        root = Path(__file__).resolve().parent.parent
        validate_versions(root)
        version = tomllib.loads((root / "Cargo.toml").read_text())["workspace"][
            "package"
        ]["version"]
        project = (root / "ios/project.yml").read_text()
        self.assertIn(f'MARKETING_VERSION: "{version}"', project)
        workflow = (root / ".github/workflows/release.yml").read_text()
        self.assertIn("uses: $/.github/workflows/ios.yml", workflow)
        self.assertIn("needs: [validate, tui, gtk, server, ios]", workflow)
        ios = (root / ".github/workflows/ios.yml").read_text()
        self.assertIn("  workflow_call:", ios)

    def test_branch_ci_coalesces_without_cancelling_release_jobs(self) -> None:
        """Use distinct reusable-workflow groups; tags must never cancel siblings."""
        root = Path(__file__).resolve().parent.parent
        for workflow in ("rust", "tui", "server", "ios"):
            text = (root / f".github/workflows/{workflow}.yml").read_text()
            self.assertIn(
                f"group: {workflow}-"
                "${{ github.ref_type }}-${{ github.head_ref || github.ref_name }}",
                text,
            )
            self.assertIn("cancel-in-progress: ${{ github.ref_type != 'tag' }}", text)
            self.assertIn(
                "${{ github.event.pull_request.draft && 'draft' || 'ready' }}", text
            )
            self.assertNotIn("  push:", text)
            self.assertIn("ready_for_review", text)
            self.assertIn("uses: $/.github/workflows/preflight.yml", text)
            self.assertIn("github.event.pull_request.draft != true", text)
            self.assertIn("always() && !cancelled()", text)

        # PR shortcuts must not weaken tag builds or their publication gate.
        for name in ("tui", "server"):
            text = (root / f".github/workflows/{name}.yml").read_text()
            self.assertIn("if: github.event_name != 'pull_request'", text)
            for target in NATIVE_TARGETS:
                self.assertIn(target, text)
        ios = (root / ".github/workflows/ios.yml").read_text()
        self.assertIn("FULL_TESTS: ${{ github.event_name != 'pull_request'", ios)
        self.assertIn('if [ "$FULL_TESTS" != true ]; then', ios)
        self.assertIn("-only-testing:PaperTrailStateTests", ios)
        self.assertNotIn("iOS-18-", ios)
        self.assertNotIn("FallbackTests.xcresult", ios)
        self.assertIn("build-for-testing", ios)
        self.assertIn("test-without-building", ios)
        self.assertIn("needs: build", ios)
        self.assertNotIn("    paths:", ios)

    def test_platform_version_drift_prevents_release(self) -> None:
        """The tag gate rejects mismatched native metadata and locked crates."""
        root = Path(__file__).resolve().parent.parent
        version = tomllib.loads((root / "Cargo.toml").read_text())["workspace"][
            "package"
        ]["version"]
        original = Path.read_text
        for relative in (
            "meson.build",
            "ios/project.yml",
            "docs/release-notes.md",
            "Cargo.lock",
            "crates/papertrail-ffi/Cargo.toml",
            "data/io.github.maennlse.paper-trail.metainfo.xml.in",
        ):

            def drift(
                path: Path, *args, target: Path = root / relative, **kwargs
            ) -> str:
                text = original(path, *args, **kwargs)
                if path == target:
                    return (
                        text.replace(version, "9.9.9")
                        .replace("version.workspace = true", 'version = "9.9.9"')
                        .replace("@APP_VERSION@", "9.9.9")
                    )
                return text

            with (
                self.subTest(file=relative),
                patch.object(Path, "read_text", drift),
                self.assertRaises(ValueError),
            ):
                validate_versions(root)

    def test_windows_allows_system_crypto_but_rejects_dynamic_crt(self) -> None:
        """System randomness DLLs are allowed, but the C runtime stays static."""
        binary = self.root / "paper-trail-tui.exe"
        with (
            patch(
                "package_tui.windows_imports",
                return_value=["bcryptprimitives.dll", "combase.dll"],
            ),
            patch("package_tui.subprocess.run") as run,
        ):
            verify(binary, "x86_64-pc-windows-msvc")
            self.assertEqual(run.call_count, 2)
        for library in ("vcruntime140.dll", "msvcp140.dll", "third-party.dll"):
            with (
                patch("package_tui.windows_imports", return_value=[library]),
                self.assertRaises(ValueError),
            ):
                verify(binary, "aarch64-pc-windows-msvc")

    def test_collect_only_expected_assets_and_checksum_manifest(self) -> None:
        """Debug binaries/screenshots are not accidentally published."""
        source = self.artifacts()
        (source / "debug.png").write_bytes(b"not a release asset")
        destination = self.root / "release"
        collect(source, destination)
        self.assertEqual(len(PACKAGES), 17)
        self.assertIn("paper-trail-ios-arm64-unsigned.ipa", PACKAGES)
        self.assertEqual(len(list(destination.iterdir())), 35)
        self.assertFalse((destination / "debug.png").exists())
        lines = (destination / "SHA256SUMS").read_text(encoding="utf-8").splitlines()
        self.assertEqual(len(lines), 17)
        for line in lines:
            digest, name = line.split()
            self.assertEqual(
                hashlib.sha256((destination / name).read_bytes()).hexdigest(), digest
            )

    def test_missing_package_prevents_collection(self) -> None:
        """No publication stage is created when one target is missing."""
        source = self.artifacts()
        for name in PACKAGES:
            with self.subTest(package=name):
                path = next(source.rglob(name))
                data = path.read_bytes()
                path.unlink()
                destination = self.root / "release"
                with self.assertRaises(ValueError):
                    collect(source, destination)
                self.assertFalse(destination.exists())
                path.write_bytes(data)

    def test_corrupt_package_prevents_collection(self) -> None:
        """Checksums must verify before staging any files."""
        source = self.artifacts()
        for name in PACKAGES:
            with self.subTest(package=name):
                path = next(source.rglob(name))
                data = path.read_bytes()
                path.write_bytes(b"corrupt")
                with self.assertRaises(ValueError):
                    collect(source, self.root / "release")
                self.assertFalse((self.root / "release").exists())
                path.write_bytes(data)

    def test_server_and_tui_workflows_cover_the_same_six_release_targets(self) -> None:
        """A new target cannot be published without matching both native workflows."""
        root = Path(__file__).resolve().parent.parent
        self.assertEqual(len(NATIVE_TARGETS), 6)
        for component in ("tui", "server"):
            workflow = (root / f".github/workflows/{component}.yml").read_text(
                encoding="utf-8"
            )
            self.assertEqual(workflow.count("target: "), 6)
            for target in NATIVE_TARGETS:
                with self.subTest(component=component, target=target):
                    self.assertEqual(workflow.count(f"target: {target}\n"), 1)
                    extension = "zip" if "windows" in target else "tar.gz"
                    self.assertIn(
                        f"paper-trail-{component}-{target}.{extension}", PACKAGES
                    )

    def test_server_archives_contain_only_the_binary_and_public_documentation(
        self,
    ) -> None:
        """All six archives exclude database, config, keys and local credentials."""
        docs = self.root / "docs"
        docs.mkdir()
        (docs / "server-release.md").write_text("Server deployment", encoding="utf-8")
        (self.root / "papertrail.sqlite3").write_bytes(b"DATABASE_PRIVATE")
        (self.root / "introspection-secret").write_bytes(b"CREDENTIAL_PRIVATE")
        for target in NATIVE_TARGETS:
            with self.subTest(target=target):
                executable = "paper-trail-server" + (
                    ".exe" if "windows" in target else ""
                )
                binary = self.root / "target" / target / "release" / executable
                binary.parent.mkdir(parents=True)
                binary.write_bytes(b"synthetic executable")
                binary.chmod(0o755)
                with patch("package_tui.verify") as check:
                    archive = package_server(self.root, target)
                check.assert_called_once_with(binary, target, check_version=False)
                if "windows" in target:
                    with zipfile.ZipFile(archive) as bundle:
                        self.assertEqual(bundle.namelist(), [executable, "README.md"])
                        self.assertEqual(bundle.read("README.md"), b"Server deployment")
                else:
                    with tarfile.open(archive) as bundle:
                        self.assertEqual(bundle.getnames(), [executable, "README.md"])
                        self.assertTrue(bundle.getmember(executable).mode & 0o111)
                        self.assertEqual(
                            bundle.extractfile("README.md").read(), b"Server deployment"
                        )
                sidecar = archive.with_name(f"{archive.name}.sha256")
                self.assertEqual(
                    sidecar.read_text(encoding="utf-8"),
                    f"{hashlib.sha256(archive.read_bytes()).hexdigest()}  {archive.name}\n",
                )

    def test_server_smoke_test_only_requests_help(self) -> None:
        """Packaging cannot start a server or require deployment credentials."""
        binary = self.root / "paper-trail-server"
        for target in NATIVE_TARGETS:
            with self.subTest(target=target):
                with (
                    patch("package_tui.windows_imports", return_value=["bcrypt.dll"]),
                    patch(
                        "package_tui.subprocess.check_output",
                        return_value="No dynamic dependencies\n",
                    ),
                    patch("package_tui.subprocess.run") as run,
                ):
                    verify(binary, target, check_version=False)
                run.assert_called_once()
                self.assertEqual(run.call_args.args[0], [str(binary), "--help"])

    def test_linux_artifacts_must_be_fully_static(self) -> None:
        """Reject an interpreter or dynamic library even if the executable runs."""
        for headers, dynamic in [("INTERP", ""), ("", "NEEDED libcrypto.so")]:
            with self.subTest(headers=headers, dynamic=dynamic):
                with (
                    patch(
                        "package_tui.subprocess.check_output",
                        side_effect=[headers, dynamic],
                    ),
                    patch("package_tui.subprocess.run") as run,
                    self.assertRaises(ValueError),
                ):
                    verify(self.root / "server", "x86_64-unknown-linux-musl")
                run.assert_not_called()

    def test_duplicate_package_prevents_collection(self) -> None:
        """Artifact flattening must not silently overwrite an asset."""
        source = self.artifacts()
        (source / PACKAGES[0]).write_bytes(b"duplicate")
        with self.assertRaises(ValueError):
            collect(source, self.root / "release")

    def test_checksum_path_traversal_is_rejected(self) -> None:
        """Checksum filenames cannot redirect staging outside the output folder."""
        source = self.artifacts()
        path = next(source.rglob(f"{PACKAGES[0]}.sha256"))
        path.write_text("0" * 64 + "  ../unwanted\n", encoding="utf-8")
        with self.assertRaises(ValueError):
            collect(source, self.root / "release")

    def test_existing_destination_is_not_overwritten(self) -> None:
        """Never delete or replace unrelated local files."""
        source = self.artifacts()
        destination = self.root / "release"
        destination.mkdir()
        (destination / "keep").write_text("keep", encoding="utf-8")
        with self.assertRaises(ValueError):
            collect(source, destination)
        self.assertEqual((destination / "keep").read_text(encoding="utf-8"), "keep")

    def test_native_gtk_archive_has_executable_documentation_and_build_info(
        self,
    ) -> None:
        """The dynamic GTK download is explicit about its system dependencies."""
        binary = self.root / "target/release/paper-trail"
        binary.parent.mkdir(parents=True)
        docs = self.root / "docs"
        docs.mkdir()
        (docs / "desktop-release.md").write_text("GTK requirements", encoding="utf-8")
        distribution = self.root / "os-release"
        distribution.write_text('NAME="Test Linux"\n', encoding="utf-8")
        libraries = "libgtk-4.so.1\nlibadwaita-1.so.0\nlibgtksourceview-5.so.0\n"
        for architecture, machine in ARCHITECTURES.items():
            with self.subTest(architecture=architecture):
                binary.write_bytes(
                    b"\x7fELF\x02\x01" + bytes(12) + machine.to_bytes(2, "little")
                )
                binary.chmod(0o755)
                with patch(
                    "package_desktop.subprocess.check_output",
                    side_effect=[libraries, "versions"],
                ):
                    archive = package(
                        self.root, distribution, architecture=architecture
                    )
                self.assertEqual(
                    archive.name, f"paper-trail-gtk-linux-{architecture}.tar.gz"
                )
                with tarfile.open(archive) as bundle:
                    self.assertEqual(
                        bundle.getnames(),
                        ["paper-trail", "README.md", "BUILD-INFO.txt"],
                    )
                    self.assertTrue(bundle.getmember("paper-trail").mode & 0o111)
                    info = bundle.extractfile("BUILD-INFO.txt")
                    self.assertIsNotNone(info)
                    contents = info.read()
                    self.assertIn(b"not a standalone/static binary", contents)
                    self.assertIn(f"Architecture: {architecture}".encode(), contents)
                self.assertEqual(
                    archive.with_suffix(".gz.sha256").read_text(),
                    f"{hashlib.sha256(archive.read_bytes()).hexdigest()}  {archive.name}\n",
                )

    def test_gtk_wrong_or_unsupported_architectures_fail_before_packaging(self) -> None:
        """Never label an x86 binary as ARM64, accept a truncated header, or run ldd."""
        binary = self.root / "paper-trail"
        for header, expected in [
            (b"", None),
            (b"\x7fELF\x02\x01", None),
            (b"\x7fELF\x02\x01" + bytes(12) + b"\x03\x00", None),
            (b"\x7fELF\x02\x01" + bytes(12) + b"\x3e\x00", "aarch64"),
            (b"\x7fELF\x02\x01" + bytes(12) + b"\xb7\x00", "x86_64"),
        ]:
            binary.write_bytes(header)
            with patch("package_desktop.subprocess.check_output") as check:
                with self.assertRaises(ValueError):
                    package(self.root, binary=binary, architecture=expected)
                check.assert_not_called()
            self.assertFalse((self.root / "dist").exists())

    def test_gtk_workflows_build_both_architectures_and_require_all_four_packages(
        self,
    ) -> None:
        """GTK and Flatpak each run natively with architecture-separated artifacts."""
        root = Path(__file__).resolve().parent.parent
        workflow = (root / ".github/workflows/rust.yml").read_text()
        self.assertEqual(set(GTK_ARCHITECTURES), set(ARCHITECTURES))
        for architecture in GTK_ARCHITECTURES:
            self.assertEqual(workflow.count(f"arch: {architecture}\n"), 2)
            for extension in ("tar.gz", "flatpak"):
                self.assertIn(
                    f"paper-trail-gtk-linux-{architecture}.{extension}", PACKAGES
                )
        self.assertEqual(workflow.count("runner: ubuntu-24.04-arm\n"), 2)
        self.assertIn("arch: ${{ matrix.arch }}", workflow)
        self.assertIn("cache-key: flatpak-builder-${{ matrix.arch }}-", workflow)
        self.assertIn("package_desktop.py --arch ${{ matrix.arch }}", workflow)


if __name__ == "__main__":
    unittest.main()
