#!/bin/sh
# Keep the optional analysis environment outside every boot image.
set -eu
rev=c41a67a6e4a1832d0af964e4880f3f930863f602
src=build/skillspector-src
dest=build/skillspector-locked-$rev
mkdir -p build
if [ ! -d "$src" ]; then
    git init -q "$src"
    git -C "$src" fetch --depth=1 https://github.com/NVIDIA/SkillSpector.git "$rev"
    git -C "$src" checkout --detach FETCH_HEAD
fi
test "$(git -C "$src" rev-parse HEAD)" = "$rev"
test -z "$(git -C "$src" status --porcelain)"
if [ -f "$dest/.complete" ] && [ -f "$dest/skillspector-2.14.0.dist-info/METADATA" ]; then exit 0; fi
stage=$(mktemp -d "$PWD/build/scanner.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/source" "$stage/runtime"
git -C "$src" archive "$rev" pyproject.toml uv.lock src README.md LICENSE THIRD_PARTY_NOTICES.md | tar -xf - -C "$stage/source"
export UV_CACHE_DIR="$PWD/build/uv-cache"
uv export --offline --project "$stage/source" --frozen \
    --no-dev --no-emit-project --no-header --format requirements-txt \
    -o "$stage/source/requirements.txt" >/dev/null
"${ENGINE:-podman}" run --rm --security-opt=no-new-privileges --cap-drop=all \
    -v "$stage/source:/source:ro" -v "$stage/runtime:/runtime" \
    docker.io/library/python:3.12-slim-bookworm@sha256:8a7e7cc04fd3e2bd787f7f24e22d5d119aa590d429b50c95dfe12b3abe52f48b \
    python -m pip install --disable-pip-version-check --no-cache-dir --no-compile --target /runtime \
        --require-hashes --only-binary=:all: -r /source/requirements.txt
uv export --offline --project "$stage/source" --frozen --no-emit-project --extra dev --no-hashes \
    -o "$stage/constraints.txt" >/dev/null
uv build --wheel --build-constraints "$stage/constraints.txt" -o "$stage/wheels" "$stage/source"
unzip -q "$stage"/wheels/skillspector-*.whl -d "$stage/runtime"
test -f "$stage/runtime/skillspector-2.14.0.dist-info/METADATA"
if [ -d "$dest" ]; then echo 'Move the incomplete scanner installation aside first' >&2; exit 1; fi
touch "$stage/runtime/.complete"
mv "$stage/runtime" "$dest"
