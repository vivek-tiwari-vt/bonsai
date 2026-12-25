# Branch-local app installs

Attach the desktop extension and use the guest console. The launcher calls `agentd run --desktop` to work as UID 1000 in the extension, with the selected branch mounted at `/workspace`. Source files must be trusted and appropriate for the guest architecture. The operator supplies the app ID, package type, and local input explicitly. There is no shell evaluation or package download step.

```sh
cd /
DESKTOP_BACKEND=virtual agentctl mode set headful
app=/desktop/usr/bin/bonsai-app
"$app" doctor
snapshot=$(agentctl checkpoint create before-terminal)
branch=$(agentctl branch spawn "$snapshot" --count 1)
agentd run --branch "$branch" --desktop cp /usr/bin/foot /workspace/foot
"$app" --branch "$branch" install org.bonsai.Terminal native foot
"$app" --branch "$branch" run org.bonsai.Terminal --version
"$app" --branch "$branch" --wayland run org.bonsai.Terminal -T Branch /bin/sh -ec 'echo hello > "$HOME/greeting"'
agentctl branch commit "$branch"
"$app" run org.bonsai.Terminal --version
agentctl branch rollback "$snapshot"
agentctl mode set headless
```

Rollback restores the entire workspace. For a rejected trial, discard the uncommitted branch with `agentctl branch discard "$branch"` instead of committing it. Replacing an installed ID is refused. Discard an unsuccessful install branch to clean up its partial files.

Sessions normally have no display access. For trusted applications only, `--wayland run` makes the human compositor's display socket available to the app and its child processes. The D-Bus and desktop control sockets stay private. An app can interact with the desktop and clipboard through Wayland. The console waits for the foreground app to exit. Close it before detaching or changing branches.

## Optional workstation packages

Build on the guest architecture. Use `make -B desktop-image BONSAI_RUNTIMES='nix flatpak'` to include these Alpine packages. Add `wine` to the list on a machine with enough memory for a 3 GiB build stage. Omit the variable and rebuild with `-B` to return to the default extension. An unsupported name or unavailable package fails the build. The launcher does not install an application library, a Nix store closure, Flatpak platforms, Steam or Proton. Provision them in the trusted extension before packing it. Check the runtime's resource requirements before use because the default per-session memory limit is 64 MiB.

| Kind | Source | Runtime requirement |
| --- | --- | --- |
| `native` | One executable in the workspace | Its interpreter and libraries must be in the extension. |
| `appimage` | A compatible, self-contained AppImage | The image must support [extract-and-run](https://docs.appimage.org/user-guide/troubleshooting/fuse.html). No FUSE mount is requested. |
| `flatpak` | A local `.flatpak` bundle matching the app ID | [Flatpak](https://docs.flatpak.org/en/latest/flatpak-command-reference.html), sandbox support, and a compatible preinstalled runtime. The launcher uses a separate user installation and skips dependency downloads. |
| `nix` | Absolute `/nix/store/HASH-PACKAGE/bin/PROGRAM` | The extension must already contain that closure. The launcher [queries the local store](https://nix.dev/manual/nix/latest/command-ref/nix-store/query.html) and adds a branch-local link. |
| `wine` | A standalone Windows executable | A compatible Wine executable and CPU architecture. |
| `proton` | A standalone Windows executable | Proton on PATH and a provisioned Steam tree at `/opt/steam`. |

All non-Nix inputs are single filenames under `/workspace`. Each app uses `.bonsai-apps/APP_ID` for its files, home directory, XDG data and runtime prefixes. Each session still has access to its whole branch. The prefix organizes state and does not enforce isolation between applications in one branch.

`doctor` checks for external tools. Native and AppImage use the guest's executable loader, so their checks cannot confirm that a particular binary will work. The default extension omits Flatpak, Nix, Wine, and Proton. The test in `tests/compat/probe.sh` installs BusyBox, Foot, Mousepad and NetSurf GTK in one branch. It opens a terminal and checks the editor and browser windows using an offline HTML page before promoting and rolling back the workspace. Windows applications require separate checks.

Run `make verify-compat` for the guest install, promotion, and rollback tests. Separately, `tests/compat/packages.sh` uses Podman and network access to install Nix and Flatpak tools in a disposable Alpine container. It creates local fixtures, launches a Nix store program and verifies that a Flatpak bundle registers only in its app prefix. This check omits the Flatpak platform and GUI launch. Restricted containers may report denied bubblewrap mounts during registration.

## Verify Windows command-line compatibility

On an ARM64 host with Rust (including `rust-lld`), clang and OpenSSL, run
`make ACCEL=hvf verify-wine` or select `ACCEL=kvm` on Linux. Use a separate
build directory for each CPU architecture. The test downloads Wine from
Alpine, checks the machine type of its Windows command interpreter and
packs a separate read-only disk. The headless image contains no Wine files.

The [probe](../../../tests/compat/wine-probe.sh) checks the guest clock and
`/dev/ntsync` before launching Wine. A cold boot at the Unix epoch can
prevent Wine's initial DOS drive lookup. The QEMU ARM profile uses the
PL031 clock. The test installs Wine's ARM64 `cmd.exe` using the branch
launcher and invokes a [Windows utility](../../../tests/compat/wincheck.c)
compiled on the host. It uses CreateFileW and WriteFile to leave a
receipt. The test checks branch isolation, promotes the prefix and receipt,
then rolls both back.

The VM has 2 GiB of RAM with a 1 GiB session limit during Wine startup.
The workspace is memory-backed. Keep space for the prefix even after
the process exits. A passing test covers these ARM64 console applications.
It cannot establish x86 translation, graphical acceleration, game or
Proton compatibility. Device presence alone does not establish that Wine
used NTSYNC on any particular call.
