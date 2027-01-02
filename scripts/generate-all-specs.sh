#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
output="$repo_root/SOLARIX_ALL_SPECS.md"
temporary="$(mktemp)"
trap 'rm -f "$temporary"' EXIT

{
    printf '%s\n\n' '# Solarix v0.3.0 — Complete Architecture Specifications'
    documents=(
        README.md
        IMPLEMENTATION_CONTRACT_ADDENDUM.md
        COMPILER_SPEC.md
        COMPONENT_MODEL_SPEC.md
        REACTIVITY_SPEC.md
        SCHEDULER_SPEC.md
        DOM_RUNTIME_SPEC.md
        DYNAMIC_RANGES_AND_LISTS_SPEC.md
        EVENTS_SPEC.md
        SSR_HYDRATION_SPEC.md
        MEMORY_LIFECYCLE_SPEC.md
        DEV_SERVER_SPEC.md
        ROUTER_SPEC.md
    )
    for index in "${!documents[@]}"; do
        document="${documents[$index]}"
        printf '%s\n' '---' "# Document: $document"
        cat "$repo_root/$document"
        if (( index + 1 < ${#documents[@]} )); then
            printf '\n'
        fi
    done
} >"$temporary"

if [[ "${1:-}" == '--check' ]]; then
    cmp --silent "$temporary" "$output"
else
    cp "$temporary" "$output"
fi
