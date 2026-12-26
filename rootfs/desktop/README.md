# Detachable desktop

The desktop uses a separate Rust workspace and a read-only SquashFS extension. Niri supplies the Smithay-based Wayland compositor. The Iced shell uses software rendering and builds its interactive controls from AccessKit nodes. The MCP bus forwards `sys.ui.get_tree` and `sys.ui.act` only while the UI socket exists.

## Run in a VM

Build the extension on the same architecture as the guest. On an Apple Silicon host with QEMU and a Rust compiler available, run the following from the repository root.

```sh
make kernel desktop-image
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

The [AT-SPI helper](widget.c) runs inside the packaged editor's private
namespaces. The shell connects to the socket named for the focused Niri
process ID in the root-owned runtime. Only the editor receives a listener.
The helper checks the shell's peer UID and selects the editor by its PID
inside that namespace on its private accessibility bus. It rescans on each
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

Run `agentctl mode set headless` to stop all processes in the desktop cgroup, remove the semantic socket and unmount the extension. **Catalog files disappear when that application exits.** The desktop's own home, runtime and temporary files live on tmpfs and disappear on detach. Use a branch-managed installation for durable files via `bonsai-app`. See [compat](compat/).

## Physical seat

On a Linux workstation with DRM, seat access and input devices, `agentctl mode set headful` starts seatd and a Niri session. By default the script checks that the serial on `/dev/vdb` is `bonsai-desktop`. To select a trusted SquashFS device explicitly, set `DESKTOP_DEVICE`. This overrides the serial check. Physical hardware needs matching drivers and firmware. The ARM64 microVM config does not include them. Use the workstation kernel for NTSYNC support.

## Catalog and trust

The packaged catalog at `/etc/bonsai/apps.json` is operator-owned. Its three launchers and the terminal shortcut use the [namespace supervisor](catalog.c). It accepts a single fixed choice from UID 1001, never paths, arguments, environment strings or shell input. The supervisor starts up to 32 concurrent applications with separate PID, mount, IPC and network namespaces. A shared 256-task limit covers UID 1002 and its threads. Each launch gets its own read-only procfs view, empty sysfs view, minimal devices, private PTYs, temporary storage and home. The launcher disconnects the controlling terminal, resets standard streams to a private null device and pins the Wayland socket into the new runtime. The compositor's home, session bus, seat, Niri and semantic control sockets stay outside it.

The packaged launcher runs with `--operator-only`. It checks Linux peer credentials before reading any request and accepts only guest UID 0. The supervisor bind-mounts the listening socket at `/run/agentos/ui.sock` so replacing the desktop-owned path cannot redirect requests. The MCP bridge and console remain privileged. The standalone development launcher permits same-user clients by default.

[The session guard](session-guard.c) applies no-new-privileges and seccomp after dropping to UID 1001 for the display and shell, and UID 1002 for packaged applications. It limits new sockets to Unix and Netlink, blocks namespace creation, tracing, mount operations and io_uring, and checks live denials before starting the session. Seatd remains a separate privileged process for physical seats. No user namespaces or setuid binaries are needed by the supervisor.

The shared Wayland display can convey clipboard data, input and other compositor protocols. Applications share the desktop cgroup and guest kernel. Use different VMs for different trust domains. Adding a direct executable, AppImage, assistant, Flatpak, Nix, Wine or Proton entry to a custom catalog would run it with the shell's own privileges. Keep such entries trusted and outside the packaged catalog. Rebuild the extension and shell together when upgrading the socket policy.

An `agentd run --desktop` session gets a private runtime directory without the human desktop's sockets. For trusted applications, `agentd run --desktop --wayland` also binds the single display socket into that namespace as `/run/user/wayland-0`. The app can open windows and may access shared desktop resources such as the clipboard. The UI bridge, Niri management socket and session bus remain outside the private runtime. Close such applications before detaching the desktop.

## Development checks

- `cargo test --locked --manifest-path crates/semantic-desktop/Cargo.toml` runs the launcher and bridge tests. Set `BONSAI_TEST_GUI=1` to open a real Iced test window. This host test uses a simulated Niri socket.
- `make ACCEL=hvf verify-desktop` uses a real guest, Wayland compositor and Unix MCP transport. It checks the RAM gate, inherited process restrictions, denied socket access by UID 1001 and control after path replacement. It compares live namespace IDs, process limits, console descriptors and file visibility across Foot, Mousepad and NetSurf. Two simultaneous editors must have separate widget endpoints and reject stale edits. The probe then checks branch access and detaches the desktop.
- `rootfs/desktop/build.sh virtual` inside the Alpine builder creates a smaller Weston-only extension for a launcher smoke check. It deliberately omits Niri and the multiwindow check.
- `tests/desktop/wayland.sh` is for an isolated disposable Alpine builder after compiling the Linux shell. It installs test dependencies in that container.

## Image decoding

Rebuild the kernel and desktop together. The [provider check](guard-providers.sh) permits the packaged Glycin raster and SVG helpers. Each must link the [decoder guard](image-guard.c). The build removes GTK’s legacy in-process XPM plugin and the SVG directory-sharing request. A change in helpers, registration commands or GTK loader modules requires review.

The guard checks the connected Unix peer, keeps its D-Bus channel and replaces standard streams with the null device. Before processing input, it requires a [Landlock](https://docs.kernel.org/userspace-api/landlock.html) ruleset with no granted paths or TCP access, a synchronized syscall allowlist and live denial checks. The helper exits with status 125 on any setup failure. It cannot open paths, create sockets, execute programs or add executable mappings. Each helper has limits of 512 MiB of address space, 128 MiB per output file, 64 file descriptors and 10 CPU seconds. Large images can exceed these limits.

GTK can still warn that Glycin cannot use Bubblewrap. Jobs and desktop sessions prohibit the required namespace creation. Bonsai enforces its own controls in the packaged helper. Keep inputs trusted. This guard does not cover separate codecs inside browsers or arbitrary applications, or protect one Wayland client from another.

Run `make ACCEL=hvf verify-compat` and `make ACCEL=hvf verify-workstation` on Apple Silicon. The [guest test](../../tests/compat/probe.sh) temporarily masks the guard in a disposable VM, checks that PNG, SVG and XPM fail, restores the guard and decodes all three. It also checks malformed input and invalid control channels.
