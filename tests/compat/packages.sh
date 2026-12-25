#!/bin/sh
# Create our own test packages in a disposable Alpine environment.
set -eu
cd "$(dirname "$0")/../.."
podman run --rm -i -v "$PWD/rootfs/desktop/compat:/compat:ro" docker.io/library/alpine:3.25.1 sh -ec '
    apk add --no-cache nix flatpak su-exec >/dev/null
    mkdir -p /workspace /nix/store /nix/var/nix
    chown -R 1000:1000 /workspace /nix
    echo "agent:x:1000:1000:agent:/workspace:/bin/sh" >> /etc/passwd
    echo agent:x:1000: >> /etc/group
    exec su-exec 1000:1000 sh -es
' <<'CHECKS'
cd /workspace
export HOME=/workspace XDG_RUNTIME_DIR=/workspace/run NIX_CONFIG="build-users-group ="
mkdir -m 700 "$XDG_RUNTIME_DIR"
app=/compat/bonsai-app

"$app" doctor nix
nix-store --init
mkdir -p sample/bin
printf '#!/bin/sh\necho "$HOME"\n' > sample/bin/hello
chmod +x sample/bin/hello
store=$(nix-store --add /workspace/sample)
"$app" install org.bonsai.Nix nix "$store/bin/hello"
test "$("$app" run org.bonsai.Nix)" = /workspace/.bonsai-apps/org.bonsai.Nix/home

"$app" doctor flatpak
arch=$(flatpak --default-arch)
mkdir -p bundle/files/bin bundle/export
cp sample/bin/hello bundle/files/bin/
cat > bundle/metadata <<EOF
[Application]
name=org.bonsai.Sample
runtime=org.freedesktop.Platform/$arch/24.08
sdk=org.freedesktop.Sdk/$arch/24.08
command=hello
EOF
flatpak build-export repo bundle stable
flatpak build-bundle repo test.flatpak org.bonsai.Sample stable
"$app" install org.bonsai.Sample flatpak test.flatpak
if flatpak info --user org.bonsai.Sample >/dev/null 2>&1; then exit 1; fi
FLATPAK_USER_DIR=/workspace/.bonsai-apps/org.bonsai.Sample/flatpak flatpak info --user org.bonsai.Sample
echo AGENTOS_PACKAGES_OK
CHECKS
