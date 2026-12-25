# VM and cgroup freezer

The library uses cgroup v2 and waits for the kernel's `frozen` event after
each request. The separate Rust binary is a host client for an existing
Firecracker API socket. It accepts the following forms.

```sh
vm-freezer SOCKET pause
vm-freezer SOCKET resume
vm-freezer SOCKET full STATE MEMORY
vm-freezer SOCKET diff STATE MEMORY
vm-freezer SOCKET restore STATE MEMORY
```

Use unique destination paths visible inside the Firecracker process. Snapshot
creation pauses the VM and leaves it paused even on failure. Take the matching
disk checkpoint before resuming. Differential snapshots require dirty-page
tracking. Restore a complete state and memory pair with matching backing
storage into a new idle Firecracker process. Rebase differential layers into
a complete memory file first. This client does not allocate VMs, copy disks
or rebase files. Unit tests use a mock API socket. A real KVM host is needed
for snapshot acceptance.
