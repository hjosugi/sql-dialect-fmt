#!/usr/bin/env bash
set -euo pipefail

VSIX_PATH="${1:-}"
if [ -z "$VSIX_PATH" ] || [ ! -f "$VSIX_PATH" ]; then
  echo "usage: scripts/publish-vscode-marketplace.sh PATH_TO.vsix" >&2
  exit 2
fi
VSIX_PATH="$(realpath "$VSIX_PATH")"

# vsce's own dependency tree prints npm deprecation notices that nothing here can act on.
vsce() {
  npm_config_loglevel=error npx --yes @vscode/vsce@4.1.1 "$@"
}

case "${VSCE_AUTH_MODE:-pat}" in
  pat)
    if [ -z "${VSCE_PAT:-}" ]; then
      echo "::error::VSCE_PAT secret is required when VSCE_AUTH_MODE=pat" >&2
      exit 1
    fi
    vsce publish --packagePath "$VSIX_PATH" -p "$VSCE_PAT"
    ;;
  azure)
    vsce publish --packagePath "$VSIX_PATH" --azure-credential
    ;;
  oidc)
    # Marketplace Trusted Publishing: the job needs `id-token: write`.
    vsce publish --packagePath "$VSIX_PATH" --oidc
    ;;
  *)
    echo "::error::unsupported VSCE_AUTH_MODE: ${VSCE_AUTH_MODE:-}" >&2
    exit 1
    ;;
esac
