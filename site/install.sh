#!/bin/sh
set -eu

REPOSITORY="WeenSpace/weenspace-cli"
VERSION="latest"
HOME_DIR=${HOME:-}
INSTALL_DIR=${WS_INSTALL_DIR:-}

usage() {
    cat <<'EOF'
Install ws from the official GitHub Releases.

Usage: install.sh [--version VERSION] [--install-dir DIRECTORY]

Options:
  --version VERSION       Install a release tag (for example, v1.2.3). Default: latest
  --install-dir DIRECTORY
                          Install directory. Default: ~/.local/bin
  -h, --help              Show this help

WS_INSTALL_DIR can also set the install directory.
EOF
}

fail() {
    printf 'ws installer: %s\n' "$*" >&2
    exit 1
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --version)
            [ "$#" -ge 2 ] || fail "--version requires a value"
            VERSION=$2
            shift 2
            ;;
        --install-dir)
            [ "$#" -ge 2 ] || fail "--install-dir requires a value"
            INSTALL_DIR=$2
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            fail "unknown option: $1 (try --help)"
            ;;
    esac
done

[ -n "$HOME_DIR" ] ||
    fail "HOME is not set; the workspace template needs a home directory"
if [ -z "$INSTALL_DIR" ]; then
    INSTALL_DIR="$HOME_DIR/.local/bin"
fi
[ -n "$INSTALL_DIR" ] || fail "install directory cannot be empty"

case "$VERSION" in
    latest)
        RELEASE_URL="https://github.com/$REPOSITORY/releases/latest/download"
        ;;
    *)
        case "$VERSION" in
            *[!A-Za-z0-9._-]*|'')
                fail "invalid version '$VERSION'"
                ;;
        esac
        case "$VERSION" in
            v*) TAG=$VERSION ;;
            *) TAG="v$VERSION" ;;
        esac
        RELEASE_URL="https://github.com/$REPOSITORY/releases/download/$TAG"
        ;;
esac

OS=$(uname -s)
ARCH=$(uname -m)
case "$OS:$ARCH" in
    Linux:x86_64|Linux:amd64)
        TARGET="x86_64-unknown-linux-gnu"
        ;;
    Linux:aarch64|Linux:arm64)
        TARGET="aarch64-unknown-linux-gnu"
        ;;
    Darwin:x86_64|Darwin:amd64)
        TARGET="x86_64-apple-darwin"
        ;;
    Darwin:arm64|Darwin:aarch64)
        TARGET="aarch64-apple-darwin"
        ;;
    *)
        fail "unsupported platform: $OS/$ARCH"
        ;;
esac

ARCHIVE="ws-$TARGET.tar.gz"
TMP_DIR=$(mktemp -d "${TMPDIR:-/tmp}/ws-install.XXXXXX") ||
    fail "could not create a temporary directory"
TEMP_BINARY=""

cleanup() {
    rm -rf "$TMP_DIR"
    if [ -n "$TEMP_BINARY" ]; then
        rm -f "$TEMP_BINARY"
    fi
}
trap cleanup EXIT HUP INT TERM

download() {
    URL=$1
    DESTINATION=$2
    if command -v curl >/dev/null 2>&1; then
        curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --tlsv1.2 \
            --output "$DESTINATION" "$URL"
    elif command -v wget >/dev/null 2>&1; then
        wget --https-only --quiet --output-document="$DESTINATION" "$URL"
    else
        fail "install curl or wget and try again"
    fi
}

download "$RELEASE_URL/$ARCHIVE" "$TMP_DIR/$ARCHIVE" ||
    fail "could not download $ARCHIVE from $RELEASE_URL"
download "$RELEASE_URL/SHA256SUMS" "$TMP_DIR/SHA256SUMS" ||
    fail "could not download the release checksums"

EXPECTED=$(awk -v archive="$ARCHIVE" '$2 == archive { print $1; exit }' "$TMP_DIR/SHA256SUMS")
case "$EXPECTED" in
    ''|*[!0-9a-fA-F]*)
        fail "the release checksum file has no valid entry for $ARCHIVE"
        ;;
esac
[ "${#EXPECTED}" -eq 64 ] || fail "the release checksum has an invalid length"

if command -v sha256sum >/dev/null 2>&1; then
    ACTUAL=$(sha256sum "$TMP_DIR/$ARCHIVE" | awk '{ print $1 }')
elif command -v shasum >/dev/null 2>&1; then
    ACTUAL=$(shasum -a 256 "$TMP_DIR/$ARCHIVE" | awk '{ print $1 }')
else
    fail "install sha256sum or shasum to verify the downloaded release"
fi
[ "$ACTUAL" = "$EXPECTED" ] || fail "SHA-256 verification failed for $ARCHIVE"

ARCHIVE_FILES=$(tar -tzf "$TMP_DIR/$ARCHIVE") ||
    fail "could not inspect the release archive"
[ "$ARCHIVE_FILES" = "$(printf 'ws\nws.toml')" ] ||
    fail "release archive contains unexpected files"
tar -xzf "$TMP_DIR/$ARCHIVE" -C "$TMP_DIR" ws ws.toml ||
    fail "could not extract the release archive"
[ -f "$TMP_DIR/ws" ] || fail "release archive does not contain the ws binary"
[ -f "$TMP_DIR/ws.toml" ] || fail "release archive does not contain the workspace template"

mkdir -p "$INSTALL_DIR" || fail "could not create install directory $INSTALL_DIR"
TEMP_BINARY=$(mktemp "$INSTALL_DIR/.ws-install.XXXXXX") ||
    fail "could not stage the ws binary in $INSTALL_DIR"
cp "$TMP_DIR/ws" "$TEMP_BINARY" || fail "could not stage the ws binary"
chmod 755 "$TEMP_BINARY" || fail "could not mark ws executable"
mv -f "$TEMP_BINARY" "$INSTALL_DIR/ws" || fail "could not install ws in $INSTALL_DIR"
TEMP_BINARY=""

USER_WS_DIR="$HOME_DIR/.ws"
USER_MANIFEST="$USER_WS_DIR/.ws.toml"
mkdir -p "$USER_WS_DIR" || fail "could not create user ws directory $USER_WS_DIR"
if [ -e "$USER_MANIFEST" ] || [ -L "$USER_MANIFEST" ]; then
    [ -f "$USER_MANIFEST" ] ||
        fail "$USER_MANIFEST exists but is not a regular file"
    printf 'Preserved existing workspace template: %s\n' "$USER_MANIFEST"
else
    cp "$TMP_DIR/ws.toml" "$USER_MANIFEST" ||
        fail "could not create workspace template $USER_MANIFEST"
    printf 'Created workspace template: %s\n' "$USER_MANIFEST"
fi

printf "Installed ws (%s) to %s/ws\n" "$TARGET" "$INSTALL_DIR"
printf 'Add this directory to PATH if needed: %s\n' "$INSTALL_DIR"
