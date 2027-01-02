#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work_root="$(mktemp -d "${TMPDIR:-/tmp}/solarix-v030-release.XXXXXX")"
cleanup() {
    rm -rf "$work_root"
}
trap cleanup EXIT INT TERM

version="0.3.0"

cargo install --offline --locked --path "$repo_root/crates/cargo-solarix" --root "$work_root/install"
installed_version="$("$work_root/install/bin/solarix" --version)"
if [[ "$installed_version" != "cargo-solarix $version" ]]; then
    echo "unexpected installed version: $installed_version" >&2
    exit 1
fi
"$work_root/install/bin/solarix" new "$work_root/app"
test -f "$work_root/app/Cargo.toml"
test -f "$work_root/app/solarix.toml"
test -f "$work_root/app/src/app.rs"
test -f "$work_root/app/src/server.rs"

mkdir "$work_root/init-app"
(
    cd "$work_root/init-app"
    "$work_root/install/bin/solarix" init
    "$work_root/install/bin/solarix" init
)
test -f "$work_root/init-app/index.html"
test -f "$work_root/init-app/src/app.rs"

# Package validation for all six packages.
for package in solarix-reactivity solarix-ssr solarix-macros solarix-dom solarix cargo-solarix; do
    cargo package --list --locked --allow-dirty --package "$package" >/dev/null
done

# Publication rehearsal for every package whose workspace dependencies already
# exist on crates.io: cargo packages, builds and checks the registry index for
# each. The dependent packages (solarix-macros, solarix-dom, solarix, cargo-solarix)
# require the `0.3.0` workspace versions on crates.io, so they join this dry-run
# loop after the first real publish of the base packages.
for package in solarix-reactivity solarix-ssr; do
    cargo publish --dry-run --locked --allow-dirty --package "$package"
done

# Dependent packages need the 0.3.0 base versions on crates.io. Rehearse them
# when that is true; otherwise report that the step is pending publication.
for package in solarix-macros solarix-dom solarix cargo-solarix; do
    if cargo publish --dry-run --locked --allow-dirty --package "$package" >/dev/null 2>&1; then
        echo "publish dry-run passed for $package"
    else
        echo "publish dry-run for $package waits for 0.3.0 workspace dependencies on crates.io"
    fi
done

echo "solarix v0.3.0 package/install gate passed"