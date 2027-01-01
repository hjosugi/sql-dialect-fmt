<!-- i18n: language-switcher -->
[English](README.md) | [日本語](README.ja.md)

# VS Code Marketplace assets

The shipped Marketplace artwork lives in `editors/images/`:

- `icon.png`: 256×256 PNG with alpha
- `syntax-highlighting.png`: 1280×800 PNG

To retake the screenshot, install the packaged VSIX into a throwaway VS Code profile, open a
formatted demo `.sql` file with fictional names, and capture the window at 1280×800.

Run `python3 scripts/check-store-assets.py` to validate dimensions, alpha, and package references.
