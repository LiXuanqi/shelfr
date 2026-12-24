#!/usr/bin/env bash
set -euo pipefail

if [[ ! -t 0 || ! -t 1 ]]; then
    echo 'The playground needs a terminal. For automated checks use mise run e2e.' >&2
    exit 2
fi
if (( $# > 1 )); then
    echo 'Usage: mise run playground [-- /path/to/xstack]' >&2
    exit 2
fi

source_dir=${1:-tests/fixtures/writing}
if [[ ! -d "$source_dir/skills" || -L "$source_dir/skills" ]]; then
    echo "Expected a real skills directory under $source_dir" >&2
    exit 2
fi

target=${CARGO_TARGET_DIR:-target}
cargo build --locked --bin shelfr --target-dir "$target"
work=$(mktemp -d "${TMPDIR:-/tmp}/shelfr.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP
mkdir "$work"/{bin,home,tmp,xstack}
cp "$target/debug/shelfr" "$work/bin/"
for item in skills registry.toml skillbooks; do
    if [[ -e "$source_dir/$item" || -L "$source_dir/$item" ]]; then
        cp -RP "$source_dir/$item" "$work/xstack/"
    fi
done
# A copied symlink could lead edits back to the host.
links=$(find "$work/xstack" -type l -print)
if [[ -n "$links" ]]; then
    echo 'Playground sources must be free of symlinks.' >&2
    exit 2
fi

(
    cd "$work"
    root=$(pwd -P)
    isolated=(env -i HOME="$root/home" USERPROFILE="$root/home" TMPDIR="$root/tmp"
              PATH="$root/bin:/usr/bin:/bin" TERM="${TERM:-dumb}" HISTFILE=/dev/null)
    "${isolated[@]}" shelfr registry add ./xstack
    echo "Disposable home: $root/home"
    echo 'Try shelfr search, shelfr add --all --dry-run, and shelfr list.'
    echo 'The registry is a copy in ./xstack. Type exit to discard the session.'
    echo 'This shell still has your normal filesystem permissions.'
    "${isolated[@]}" PS1='shelfr-playground$ ' /bin/bash --noprofile --norc -i
)
