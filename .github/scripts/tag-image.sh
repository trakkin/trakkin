#!/usr/bin/env bash
set -euo pipefail

# Some registries return NAME_UNKNOWN until the first digest has a tag.
if ! tags=$(oras repo tags "$IMAGE" 2>&1); then
    [[ "$tags" == *"name unknown:"* ]] || { echo "$tags" >&2; exit 1; }
    tags=""
fi
source="$IMAGE@$DIGEST"

if [[ -n "$TAG" ]]; then
    if grep -Fxq "$TAG" <<< "$tags"; then
        current=$(oras manifest fetch --descriptor "$IMAGE:$TAG" | jq -er .digest)
        [[ "$current" == "$DIGEST" ]] || { echo "Refusing to replace $TAG" >&2; exit 1; }
    else
        oras tag "$source" "$TAG"
    fi

    # A patch for an older release line must not move newer lines backwards.
    if [[ "$TAG" != *-* ]]; then
        minor=${TAG%.*}
        major=${minor%.*}
        stable=$(printf '%s\n' "$tags" "$TAG" | grep -E '^v[0-9]+\.[0-9]+\.[0-9]+$' | sort -Vr)
        for alias in "$minor" "$major" latest; do
            [[ "$alias" != v0 ]] || continue
            newest=$(awk -v alias="$alias" 'alias == "latest" || index($0, alias ".") == 1 {print; exit}' <<< "$stable")
            if [[ "$newest" == "$TAG" ]]; then
                oras tag "$source" "$alias"
            fi
        done
    fi
fi

# Builds can finish out of order, including retries of earlier releases.
if grep -Fxq main <<< "$tags"; then
    previous=$(oras manifest fetch "$IMAGE:main" | jq -er '.annotations["org.opencontainers.image.revision"]')
    if git merge-base --is-ancestor "$GITHUB_SHA" "$previous"; then exit 0; fi
    git merge-base --is-ancestor "$previous" "$GITHUB_SHA"
fi
oras tag "$source" main
