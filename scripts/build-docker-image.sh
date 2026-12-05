#!/usr/bin/env bash
#
# Build the Brewtarget container image.  This does not create, start or replace a container:
# it only runs `docker build`.  Use `docker compose up` separately when you want to deploy.
#
#   scripts/build-docker-image.sh
#   scripts/build-docker-image.sh --tag brewtarget:dev
#   scripts/build-docker-image.sh --no-cache
#   scripts/build-docker-image.sh -- --build-arg DIOXUS_VERSION=0.7.10
#
# Set BT_IMAGE_TAG to change the default tag.  Set DOCKER to use a different Docker-compatible
# command (for example, `DOCKER=podman`).

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tag="${BT_IMAGE_TAG:-brewtarget:latest}"
docker="${DOCKER:-docker}"
no_cache=()
extra=()

usage() {
    cat <<'EOF'
Usage: scripts/build-docker-image.sh [options] [-- docker-build-args...]

Build the image only; no container is created or started.

Options:
  -t, --tag TAG       Image tag (default: $BT_IMAGE_TAG, or brewtarget:latest)
      --no-cache      Do not use Docker's build cache
  -h, --help          Show this help

Everything after `--` is passed to `docker build`.
EOF
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        -t|--tag)
            [ "$#" -ge 2 ] || { echo "error: $1 needs a tag" >&2; exit 2; }
            tag="$2"
            shift 2
            ;;
        --no-cache)
            no_cache+=(--no-cache)
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        --)
            shift
            extra+=("$@")
            break
            ;;
        *)
            echo "error: unknown option: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if ! command -v "$docker" >/dev/null 2>&1; then
    echo "error: '$docker' is not available on PATH" >&2
    echo "Install Docker, or set DOCKER to a Docker-compatible command." >&2
    exit 1
fi

cd "$root"

# The image's build context has no `.git`, so tell it which commit this is.  Without this the
# Dockerfile falls back to a digest of the sources, which identifies the build but not the commit.
if command -v git >/dev/null 2>&1 && git rev-parse --git-dir >/dev/null 2>&1; then
    commit="$(git rev-parse --short=12 HEAD)"
    if [ -n "$(git status --porcelain)" ]; then dirty=true; else dirty=false; fi
    extra=(
        --build-arg "BT_BUILD_COMMIT=$commit"
        --build-arg "BT_BUILD_DIRTY=$dirty"
        "${extra[@]}"
    )
fi

echo "Building ${tag} from ${root}/Dockerfile"
"$docker" build \
    "${no_cache[@]}" \
    --tag "$tag" \
    --file Dockerfile \
    "${extra[@]}" \
    .

echo
"$docker" image inspect --format 'Built {{join .RepoTags ", "}} ({{.Size}} bytes)' "$tag"
