#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work_root="$(mktemp -d "${TMPDIR:-/tmp}/solarix-v020-release.XXXXXX")"
cleanup() {
    rm -rf "$work_root"
}
trap cleanup EXIT INT TERM

version="0.2.0"

cargo install --offline --locked --path "$repo_root/crates/solarix-cli" --root "$work_root/install"
installed_version="$("$work_root/install/bin/solarix" --version)"
if [[ "$installed_version" != "solarix-cli $version" ]]; then
    echo "unexpected installed version: $installed_version" >&2
    exit 1
fi
"$work_root/install/bin/solarix" new "$work_root/app"
test -f "$work_root/app/Cargo.toml"
test -f "$work_root/app/solarix.toml"
test -f "$work_root/app/src/app.rsx"
test -f "$work_root/app/src/server.rs"

mkdir "$work_root/init-app"
(
    cd "$work_root/init-app"
    "$work_root/install/bin/solarix" init
    "$work_root/install/bin/solarix" init
)
test -f "$work_root/init-app/index.html"
test -f "$work_root/init-app/src/app.rsx"

# Publish rehearsal for the packages whose workspace dependencies already exist
# on crates.io: cargo packages, builds and checks the registry index for each.
for package in solarix-reactivity solarix-ssr solarix-compiler; do
    cargo publish --dry-run --locked --allow-dirty --package "$package"
done

# shortcut: cargo refuses to package the dependent packages until the workspace
# versions exist on crates.io; switch these to `cargo publish --dry-run` after
# the first real publish.
for package in solarix-dom solarix solarix-cli; do
    cargo package --list --locked --allow-dirty --package "$package" >/dev/null
done

echo "solarix v0.2.0 package/install gate passed"