#!/bin/sh
# Install Featuresmith into ~/.local/bin:
#   curl -fsSL https://raw.githubusercontent.com/abushadab/featuresmith/main/install.sh | sh
# FEATURESMITH_INSTALL_FROM=<folder> installs from a local folder instead of the latest release.
set -eu

releases=https://github.com/abushadab/featuresmith/releases/latest/download

fail() {
    echo "featuresmith install: $*" >&2
    exit 1
}

fetch() { # fetch <file name> <target>
    if [ -n "${FEATURESMITH_INSTALL_FROM:-}" ]; then
        cp "$FEATURESMITH_INSTALL_FROM/$1" "$2" || fail "cannot read $FEATURESMITH_INSTALL_FROM/$1"
    elif command -v curl >/dev/null 2>&1; then
        curl --proto '=https' --tlsv1.2 -fsSL "$releases/$1" -o "$2" || fail "cannot download $releases/$1"
    elif command -v wget >/dev/null 2>&1; then
        wget -q "$releases/$1" -O "$2" || fail "cannot download $releases/$1"
    else
        fail "curl or wget is needed"
    fi
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d ' ' -f 1
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | cut -d ' ' -f 1
    else
        fail "sha256sum or shasum is needed to check the download"
    fi
}

# Everything runs from a function, so a download of this script that breaks off does nothing.
main() {
    case $(uname -s) in
        Linux) system=unknown-linux-musl ;;
        Darwin) system=apple-darwin ;;
        *) fail "only Linux and macOS are supported (on Windows, use WSL)" ;;
    esac
    case $(uname -m) in
        x86_64 | amd64) arch=x86_64 ;;
        arm64 | aarch64) arch=aarch64 ;;
        *) fail "no release for this processor: $(uname -m)" ;;
    esac
    name=featuresmith-$arch-$system
    [ -n "${HOME:-}" ] || fail "HOME is not set"
    folder=$HOME/.local/bin

    work=$(mktemp -d "${TMPDIR:-/tmp}/featuresmith.XXXXXX") || fail "cannot create a temporary folder"
    staged=$folder/.featuresmith.new.$$
    trap 'rm -rf "$work"; rm -f "$staged"' EXIT
    trap 'exit 1' HUP INT TERM

    fetch "$name" "$work/$name"
    fetch "$name.sha256" "$work/$name.sha256"
    expected=$(cut -d ' ' -f 1 <"$work/$name.sha256")
    actual=$(sha256_of "$work/$name")
    [ "$expected" = "$actual" ] || fail "the checksum of $name does not match; nothing was installed"

    mkdir -p "$folder"
    cp "$work/$name" "$staged"
    chmod 755 "$staged"
    version=$("$staged" version) || fail "the downloaded program does not run; nothing was installed"
    mv -f "$staged" "$folder/featuresmith"
    echo "Installed $version to $folder/featuresmith"

    # `feat` is the short name. Someone else's `feat` stays as it is.
    command=feat
    other=$(command -v feat || true)
    if [ -n "$other" ] && [ "$other" != "$folder/feat" ]; then
        taken=$other
    elif [ "$(readlink "$folder/feat" || true)" = featuresmith ]; then
        taken=
    elif [ -e "$folder/feat" ] || [ -L "$folder/feat" ]; then
        taken=$folder/feat
    else
        taken=
        ln -s featuresmith "$folder/feat"
    fi
    if [ -n "$taken" ]; then
        command=featuresmith
        echo "The short name \`feat\` is already taken ($taken), so it was left alone."
    fi

    case :${PATH:-}: in
        *:"$folder":*) echo "Now run \`$command\` in your project." ;;
        *)
            echo "$folder is not on your PATH. Add this line to your shell's startup file"
            echo "(~/.profile, ~/.bashrc or ~/.zshrc), then open a new terminal:"
            echo
            # shellcheck disable=SC2016 # printed as typed
            echo '    export PATH="$HOME/.local/bin:$PATH"'
            echo
            echo "Then run \`$command\` in your project."
            ;;
    esac
}

main "$@"
