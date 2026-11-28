# CI checks

CI uses GitHub-hosted runners only; no paid runners or services are configured.

- Open/updated PRs run CI once, not again for their branch pushes.
- Draft PRs run fast checks and lint only. Marking a PR ready starts the full
  platform build matrices. Keep follow-up work draft while release recovery
  needs runner capacity.
- Formatting, Python helper tests, version parity, and Flatpak source validation
  gate expensive jobs. Super-linter runs independently for early lint feedback.
- Shared Rust tests and Clippy run once per OS, including FFI. Linux also runs
  Neovim integration tests. GTK tests and Clippy run on both Linux architectures.
  All six TUI/server targets still build and pass packaging/linkage checks.
- PR iOS builds produce reusable simulator test bundles. A separate test job runs
  every state test plus folder persistence, Find/share, search/compose, and
  deletion regression tests on iOS 26, and the existing iOS 18 fallback tests.
  Swift packages and Rust build outputs are cached. Test bundles expire after
  one day and are not downloaded by release publication.
- Release tags keep all target-specific Rust tests, the full iOS 26 UI suite,
  and iOS 18 fallback coverage. Publication still requires all 17 packages and
  verified checksums. No tag run cancels another tag run.
- Manually run **Unsigned iOS** with **full-tests** enabled (the default) to run
  the complete UI suite before a release or when investigating UI changes.

The existing required platform check names are unchanged. A final `ios` gate
requires successful fast checks, build, and simulator tests. Platform jobs
explicitly fail if fast checks fail; skipped prerequisites cannot produce green
required checks on a ready PR.
Actual runtime savings depend on cache hits and free macOS runner availability.
