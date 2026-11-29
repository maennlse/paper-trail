"""Unit tests for unsigned iOS build planning; no Xcode or note files required."""

from __future__ import annotations

import contextlib
import hashlib
import io
import json
import plistlib
import struct
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import build_ios


class IOSBuildTests(unittest.TestCase):
    """Exercise build plans without invoking Cargo or Apple tooling."""

    def test_app_plist_uses_release_version_and_build_settings(self) -> None:
        """Generated Info.plist must inherit the configured release/build versions."""
        root = Path(__file__).resolve().parent.parent
        project = (root / "ios/project.yml").read_text(encoding="utf-8")
        self.assertIn('CFBundleShortVersionString: "$(MARKETING_VERSION)"', project)
        self.assertIn('CFBundleVersion: "$(CURRENT_PROJECT_VERSION)"', project)

    def test_simulator_boot_overlaps_product_restore_and_pins_arm64(self) -> None:
        """Avoid serial cold boot and ambiguous simulator architectures."""
        root = Path(__file__).resolve().parent.parent
        workflow = (root / ".github/workflows/ios.yml").read_text(encoding="utf-8")
        simulator = workflow.split("  simulator:", 1)[1]
        boot = simulator.index("Start simulator before restoring test products")
        download = simulator.index("actions/download-artifact@")
        restore = simulator.index("Restore simulator test products")
        run = simulator.index("Run simulator UI and state tests")
        self.assertLess(boot, download)
        self.assertLess(download, restore)
        self.assertLess(restore, run)
        self.assertIn('simctl bootstatus "$DEVICE_ID" -b', simulator)
        self.assertIn("id=$DEVICE_ID,arch=arm64", simulator)
        self.assertIn("-parallel-testing-enabled NO", simulator)
        self.assertIn("test-without-building", simulator)

    def test_animation_optimization_keeps_isolation_and_normal_gesture_coverage(
        self,
    ) -> None:
        """Functional UI speedups must preserve isolation and native menu coverage."""
        root = Path(__file__).resolve().parent.parent
        app = (root / "ios/Sources/PaperTrailApp.swift").read_text(encoding="utf-8")
        self.assertIn("#if targetEnvironment(simulator)", app)
        self.assertIn("UITestConfiguration.reduceAnimations(", app)
        self.assertIn("UIView.setAnimationsEnabled(false)", app)
        self.assertIn("transaction.disablesAnimations = true", app)
        tests = (root / "ios/Tests/PaperTrailUITests.swift").read_text(encoding="utf-8")
        menu = tests.split("func testFolderMenuOrderPersistsWithoutDragHandles()", 1)[1]
        menu = menu.split("\n    func ", 1)[0]
        self.assertIn("fixtureApp(reduceAnimations: false)", menu)
        self.assertIn('app.buttons["Move Up"].tap()', menu)
        self.assertIn('app.buttons["Move Down"].tap()', menu)
        self.assertIn("XCTAssertLessThan(source.frame.minY, target.frame.minY)", menu)
        self.assertIn(
            "XCTAssertGreaterThan(source.frame.minY, target.frame.minY)", menu
        )
        workflow = (root / ".github/workflows/ios.yml").read_text(encoding="utf-8")
        self.assertIn(
            "-only-testing:PaperTrailUITests/PaperTrailUITests/"
            "testFolderMenuOrderPersistsWithoutDragHandles",
            workflow,
        )
        badges = (root / "ios/Sources/FolderBadgeList.swift").read_text(
            encoding="utf-8"
        )
        self.assertIn("view.dragInteractionEnabled = false", badges)
        self.assertNotIn("UICollectionViewDragDelegate", badges)
        project = (root / "ios/project.yml").read_text(encoding="utf-8")
        self.assertIn("- Sources/UITestConfiguration.swift", project)

    def test_ios26_minimum_preserves_accessibility_surfaces(self) -> None:
        """Liquid Glass is native-only; accessibility must not depend on OS fallbacks."""
        root = Path(__file__).resolve().parent.parent
        project = (root / "ios/project.yml").read_text(encoding="utf-8")
        self.assertIn('iOS: "26.0"', project)
        self.assertIn('IPHONEOS_DEPLOYMENT_TARGET: "26.0"', project)
        glass = (root / "ios/Sources/GlassSurface.swift").read_text(encoding="utf-8")
        self.assertIn(".glassEffect(", glass)
        self.assertIn("accessibilityReduceTransparency", glass)
        self.assertIn("contrast == .increased", glass)
        self.assertIn(".secondarySystemBackground", glass)
        self.assertNotIn("#available", glass)
        self.assertNotIn("fallback(", glass)

    def test_runestone_dependency_is_pinned_and_linked(self) -> None:
        """Regenerating the Xcode project must retain the editor dependency."""
        root = Path(__file__).resolve().parent.parent
        project = (root / "ios/project.yml").read_text(encoding="utf-8")
        self.assertIn("url: https://github.com/simonbs/Runestone", project)
        self.assertIn("revision: 592434a103a4d1ab83e14f87ac6eef569dd7a99d", project)
        self.assertIn("- package: Runestone", project)

    def test_app_icon_is_wired_to_the_asset_catalog(self) -> None:
        """Xcode must compile the checked-in universal icon into the iOS app."""
        root = Path(__file__).resolve().parent.parent
        assets = root / "ios/Resources/Assets.xcassets"
        manifest = json.loads(
            (assets / "AppIcon.appiconset/Contents.json").read_text(encoding="utf-8")
        )
        self.assertEqual(
            manifest["images"],
            [
                {
                    "filename": "AppIcon.png",
                    "idiom": "universal",
                    "platform": "ios",
                    "size": "1024x1024",
                }
            ],
        )
        project = (root / "ios/project.yml").read_text(encoding="utf-8")
        self.assertIn("ASSETCATALOG_COMPILER_APPICON_NAME: AppIcon", project)
        self.assertIn("      - Resources\n", project)

    def test_syntax_grammars_are_pinned_and_only_selected_products_are_linked(
        self,
    ) -> None:
        """Keep language support compatible with the pinned Runestone ABI."""
        root = Path(__file__).resolve().parent.parent
        project = (root / "ios/project.yml").read_text(encoding="utf-8")
        self.assertIn("revision: 15cf3a9ec3ab95e0d058b7df9f35619123c9e02d", project)
        for language in [
            "Markdown",
            "MarkdownInline",
            "JSON",
            "Python",
            "Rust",
            "JavaScript",
            "Swift",
            "TOML",
            "YAML",
            "Bash",
            "HTML",
            "CSS",
            "SQL",
        ]:
            self.assertIn(f"product: TreeSitter{language}Runestone", project)
        self.assertNotIn("product: RunestoneLanguageSupport", project)
        self.assertTrue((root / "ios/Resources/SyntaxQueries-Apache-2.0.txt").is_file())

    def test_app_icon_is_opaque_rgb_at_full_resolution(self) -> None:
        """iOS icons require a square 1024px image with no alpha/transparency."""
        icon = (
            Path(__file__).resolve().parent.parent
            / "ios/Resources/Assets.xcassets/AppIcon.appiconset/AppIcon.png"
        ).read_bytes()
        self.assertEqual(icon[:8], b"\x89PNG\r\n\x1a\n")
        self.assertEqual(icon[12:16], b"IHDR")
        self.assertEqual(
            struct.unpack(">IIBBBBB", icon[16:29]), (1024, 1024, 8, 2, 0, 0, 0)
        )
        offset = 8
        chunks = []
        while offset < len(icon):
            size = int.from_bytes(icon[offset : offset + 4], "big")
            chunks.append(icon[offset + 4 : offset + 8])
            offset += size + 12
        self.assertIn(b"IDAT", chunks)
        self.assertEqual(chunks[-1], b"IEND")
        self.assertNotIn(b"tRNS", chunks)

    def test_dry_run_creates_nothing_and_disables_signing(self) -> None:
        """A build preview is non-mutating and never requests provisioning."""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                build_ios.build(root, root / "dist", dry_run=True)
            self.assertEqual(list(root.iterdir()), [])
            commands = output.getvalue()
            self.assertIn("aarch64-apple-ios-sim", commands)
            self.assertIn("CODE_SIGNING_ALLOWED=NO", commands)
            self.assertIn("ARCHS=arm64", commands)
            self.assertNotIn("-allowProvisioningUpdates", commands)
            self.assertNotIn("--config", commands)

    def test_linux_fails_before_writing_outputs(self) -> None:
        """Unsupported hosts fail before creating build or artifact directories."""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with (
                patch("build_ios.platform.system", return_value="Linux"),
                self.assertRaisesRegex(ValueError, "requires an Apple Silicon Mac"),
            ):
                build_ios.build(root, root / "dist")
            self.assertEqual(list(root.iterdir()), [])

    def test_explicit_rust_target_and_cache(self) -> None:
        """User Cargo defaults must not redirect the library search paths."""
        command = build_ios.cargo_command(
            Path("/repo"), "build", "--target", "aarch64-apple-ios"
        )
        self.assertIn("--locked", command)
        self.assertEqual(command[command.index("--target-dir") + 1], "/repo/target/ios")

    def test_packaging_preserves_outputs_and_checksums_both_artifacts(self) -> None:
        """Only the new unsigned bundle copies enter the package."""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            products = root / "ios/build/DerivedData/Build/Products"
            (root / "Cargo.toml").write_text(
                '[workspace.package]\nversion = "9.8.7"\n', encoding="utf-8"
            )
            for sdk in build_ios.TARGETS:
                app = products / f"Release-{sdk}/PaperTrail.app"
                app.mkdir(parents=True)
                (app / "PaperTrail").write_bytes(b"executable")
                (app / "Info.plist").write_bytes(
                    plistlib.dumps(
                        {
                            "CFBundleShortVersionString": "9.8.7",
                            "CFBundleVersion": "42",
                        },
                        fmt=plistlib.PlistFormat.FMT_BINARY,
                    )
                )
            output = root / "dist"
            output.mkdir()
            previous = output / "previous.ipa"
            previous.write_bytes(b"keep")

            def fake_ditto(command: list[str], **_: object) -> None:
                source = Path(command[-2])
                self.assertTrue(source.exists())
                if source.name == "Payload":
                    self.assertTrue((source / "PaperTrail.app/PaperTrail").is_file())
                Path(command[-1]).write_bytes(b"unsigned archive")

            with patch("build_ios.subprocess.run", side_effect=fake_ditto):
                destination = build_ios.package_artifacts(root, output)
            self.assertEqual(previous.read_bytes(), b"keep")
            self.assertEqual(len(list(destination.glob("*.ipa"))), 1)
            digest = hashlib.sha256(b"unsigned archive").hexdigest()
            checksums = (destination / "SHA256SUMS").read_text()
            self.assertEqual(checksums.count(digest), 2)
            ipa = destination / "paper-trail-ios-arm64-unsigned.ipa"
            self.assertTrue(ipa.is_file())
            self.assertEqual(
                ipa.with_name(f"{ipa.name}.sha256").read_text(),
                f"{digest}  {ipa.name}\n",
            )

    def test_packaging_rejects_wrong_or_unexpanded_release_version(self) -> None:
        """Both app variants must match Cargo before any archive is produced."""
        for sdk in build_ios.TARGETS:
            for wrong in ("1.0", "$(MARKETING_VERSION)", None):
                with (
                    self.subTest(sdk=sdk, wrong=wrong),
                    tempfile.TemporaryDirectory() as directory,
                ):
                    root = Path(directory)
                    self.write_versioned_apps(root)
                    app = (
                        root
                        / "ios/build/DerivedData/Build/Products"
                        / f"Release-{sdk}/PaperTrail.app"
                    )
                    info = {"CFBundleVersion": "1"}
                    if wrong is not None:
                        info["CFBundleShortVersionString"] = wrong
                    (app / "Info.plist").write_bytes(plistlib.dumps(info))
                    with (
                        patch("build_ios.subprocess.run") as run,
                        self.assertRaisesRegex(ValueError, "version mismatch"),
                    ):
                        build_ios.package_artifacts(root, root / "dist")
                    run.assert_not_called()
                    self.assertFalse((root / "dist").exists())

    def test_packaging_rejects_missing_plist_and_inconsistent_build_numbers(
        self,
    ) -> None:
        """Incomplete or mismatched processed bundles must not enter an archive."""
        for failure in ("missing plist", "missing build", "different build"):
            with (
                self.subTest(failure=failure),
                tempfile.TemporaryDirectory() as directory,
            ):
                root = Path(directory)
                self.write_versioned_apps(root)
                app = (
                    root
                    / "ios/build/DerivedData/Build/Products"
                    / "Release-iphonesimulator/PaperTrail.app"
                )
                plist = app / "Info.plist"
                if failure == "missing plist":
                    plist.unlink()
                else:
                    info = {"CFBundleShortVersionString": "9.8.7"}
                    if failure == "different build":
                        info["CFBundleVersion"] = "2"
                    plist.write_bytes(plistlib.dumps(info))
                with (
                    patch("build_ios.subprocess.run") as run,
                    self.assertRaises(ValueError),
                ):
                    build_ios.package_artifacts(root, root / "dist")
                run.assert_not_called()
                self.assertFalse((root / "dist").exists())

    @staticmethod
    def write_versioned_apps(root: Path) -> None:
        """Create matching app metadata for isolated packaging regression tests."""
        (root / "Cargo.toml").write_text(
            '[workspace.package]\nversion = "9.8.7"\n', encoding="utf-8"
        )
        for sdk in build_ios.TARGETS:
            app = (
                root
                / "ios/build/DerivedData/Build/Products"
                / f"Release-{sdk}/PaperTrail.app"
            )
            app.mkdir(parents=True)
            (app / "Info.plist").write_bytes(
                plistlib.dumps(
                    {
                        "CFBundleShortVersionString": "9.8.7",
                        "CFBundleVersion": "1",
                    }
                )
            )

    def test_packaging_rejects_existing_signing_material(self) -> None:
        """A developer's old signed build must never leak into an unsigned artifact."""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            app = (
                root
                / "ios/build/DerivedData/Build/Products/Release-iphoneos/PaperTrail.app"
            )
            app.mkdir(parents=True)
            (app / "embedded.mobileprovision").write_bytes(b"private profile")
            with self.assertRaisesRegex(ValueError, "previously signed"):
                build_ios.package_artifacts(root, root / "dist")
            self.assertFalse((root / "dist").exists())


if __name__ == "__main__":
    unittest.main()
