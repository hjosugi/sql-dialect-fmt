<!-- i18n: language-switcher -->
[English](README.md) | [日本語](README.ja.md)

# VS Code Marketplace asset

配布する Marketplace 画像は `editors/images/` にあります。

- `icon.png`: 256×256、alpha付きPNG
- `syntax-highlighting.png`: 1280×800 PNG

screenshotを撮り直すときは、packageしたVSIXを使い捨てのVS Code profileに入れ、架空の名前の
整形済みdemo `.sql` を開いて、windowを1280×800で撮ります。

寸法、alpha、package参照は `python3 scripts/check-store-assets.py` で検査できます。
