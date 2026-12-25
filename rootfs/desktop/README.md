# Detachable desktop

The desktop uses a separate Rust workspace and a read-only SquashFS extension. Niri supplies the Smithay-based Wayland compositor. The Iced shell uses software rendering and builds its interactive controls from AccessKit nodes. The MCP bus forwards `sys.ui.get_tree` and `sys.ui.act` only while the UI socket exists.

## Run in a VM

Build the extension on the same architecture as the guest. On an Apple Silicon host with QEMU and a Rust compiler available, run the following from the repository root.

```sh
make desktop-image
DESKTOP_IMAGE=build/desktop.squashfs GUEST_RAM=768M make ACCEL=hvf shell
```

In the guest's trusted root console, attach a virtual display with the following command.

```sh
DESKTOP_BACKEND=virtual agentctl mode set headful
```

This starts a software-rendered Weston display with Niri nested inside it. It works without a physical GPU. The serial-only VM has no host graphics window. To inspect the UI from MCP, use `sys.ui.get_tree`. The following arguments to `sys.ui.act` filter the visible applications and launch the terminal.

```json
{"node_id":"search","action":"set_text","value":"Term"}
{"node_id":"app-0","action":"click"}
```

Refresh the tree before acting on numbered windows. Clicking a `window-*` node asks Niri to focus it. The shell exposes its own controls, window titles and focus. Dock and Tiles change the launcher layout. Mod+F toggles a Niri window between floating and tiled layouts.

For token-sensitive clients, use `{"compact":true}` in `sys.ui.get_tree`.
The [compact response](../../crates/mcp-sysbus/README.md#compact-desktop-responses)
groups controls by role and preserves their action IDs. It can also include
the focused text field when explicitly requested.

The workstation launcher includes Foot, Mousepad and NetSurf GTK. The browser opens a blank page. The VM's network stays disconnected. Use a local `file://` URL to view an offline document. For files inside a branch, use a branch-local browser via [the app launcher](compat/).

### Read and edit a focused GTK field

Launch Mousepad through the workstation launcher. Once the editor has focus,
call `sys.ui.get_tree` with `{"widgets":true}`. Find the `TextInput` node with
an `atspi-` ID and its parent window ID. Pass the exact ID in `sys.ui.act`
with `"action":"set_text"` and `"value":"Hello"`. This replaces the entire
field. Fetch the tree again to verify the resulting text. The default tree
omits application field contents. The editor remains unsaved.

The [AT-SPI helper](widget.c) runs as the desktop user and checks the focused
Niri window's process ID against the accessibility bus. It rescans on each
request and only accepts the matching focused, showing, editable text or
entry widget. Password roles and fields larger than 4096 UTF-8 bytes are
excluded. A one-second deadline and traversal limits bound the query. Expect
no widget for apps without compatible accessibility support or private
branch sessions. This is an opt-in feature for trusted desktop applications
and operators. Applications can mislabel sensitive content. Focus and text
may change between inspection and action.

### Command bar

Type a single-line task and press Enter, or use the first two `sys.ui.act` calls below. The submit response and subsequent `sys.ui.get_tree` responses include the latest `task_request` with a unique string `id` and the submitted `task`. The field starts as `null`. Each submission replaces the previous request. A trusted client polls for a new ID, validates the request, runs its own workflow and sends a display string back using the third call.

```json
{"node_id":"search","action":"set_text","value":"Run the workspace tests"}
{"node_id":"search","action":"submit"}
{"node_id":"result","action":"set_text","value":"All tests passed"}
```

Task and result text are limited to 4096 UTF-8 bytes each. Results can contain tabs and line breaks. They come from the MCP client and appear as plain text. The shell has no access to the live workspace by default. Never treat a task as a shell command or the displayed result as proof of a successful commit.

Run `agentctl mode set headless` to stop all processes in the desktop cgroup, remove the semantic socket and unmount the extension. **Save any documents first.** Desktop home, runtime and temporary files live on tmpfs and disappear on detach. Branch-managed installations use a separate workspace under `bonsai-app`. See [compat](compat/).

## Physical seat

On a Linux workstation with DRM, seat access and input devices, `agentctl mode set headful` starts seatd and a Niri session. By default the script checks that the serial on `/dev/vdb` is `bonsai-desktop`. To select a trusted SquashFS device explicitly, set `DESKTOP_DEVICE`. This overrides the serial check. Physical hardware needs matching drivers and firmware. The ARM64 microVM config does not include them. Use the workstation kernel for NTSYNC support.

## Catalog and trust

The packaged catalog at `/etc/bonsai/apps.json` is operator-owned. Use an array of entries with a display name, a kind and a target. Native executables, AppImages and Windows utilities need trusted paths. Flatpak accepts an installed application ID and Nix accepts an installable. Supply the corresponding runtimes in the extension before selecting Flatpak, Nix, Wine or Proton. An optional assistant executable receives the task as a single line on stdin. No model or API key is bundled.

The packaged launcher runs with `--operator-only`. It checks Linux peer credentials before reading any request and accepts only guest UID 0. The supervisor bind-mounts the listening socket at `/run/agentos/ui.sock` so replacing the desktop-owned path cannot redirect requests. The MCP bridge and console remain privileged. The standalone development launcher permits same-user clients by default.

[The session guard](session-guard.c) applies no-new-privileges and seccomp after dropping to UID 1001. Weston, Niri, the shell, catalog applications and their descendants inherit it. It limits new sockets to Unix and Netlink, blocks namespace creation, tracing, mount operations and io_uring, and checks live denials before starting the session. Seatd remains a separate privileged process for physical seats. The packaged Glycin decoders additionally apply their stricter [image filter](image-guard.c).

Keep the catalog and its contents trusted. Programs on this desktop share a user, display, D-Bus, Niri controls and writable home. The guard does not isolate them from each other. Use different VMs for different trust domains. Rebuild both the base and desktop images when upgrading the socket policy.

An `agentd run --desktop` session gets a private runtime directory without the human desktop's sockets. For trusted applications, `agentd run --desktop --wayland` also binds the single display socket into that namespace as `/run/user/wayland-0`. The app can open windows and may access shared desktop resources such as the clipboard. The UI bridge, Niri management socket and session bus remain outside the private runtime. Close such applications before detaching the desktop.

## Development checks

- `cargo test --locked --manifest-path crates/semantic-desktop/Cargo.toml` runs the launcher and bridge tests. Set `BONSAI_TEST_GUI=1` to open a real Iced test window. This host test uses a simulated Niri socket.
- `make ACCEL=hvf verify-desktop` uses a real guest, Wayland compositor and Unix MCP transport. It checks the RAM gate, inherited process restrictions, denied socket access by UID 1001 and control after path replacement. It also filters the launcher, changes its layout, launches applications on Niri, edits and reads Mousepad text, rejects an edit after focus changes and detaches the desktop.
- `rootfs/desktop/build.sh virtual` inside the Alpine builder creates a smaller Weston-only extension for a launcher smoke check. It deliberately omits Niri and the multiwindow check.
- `tests/desktop/wayland.sh` is for an isolated disposable Alpine builder after compiling the Linux shell. It installs test dependencies in that container.
