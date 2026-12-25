//! Mandatory filter inherited by every job and its descendants.
use libc::{sock_filter, sock_fprog};
use std::io;

#[cfg(target_arch = "aarch64")]
const ARCH: u32 = 0xc00000b7;
#[cfg(target_arch = "x86_64")]
const ARCH: u32 = 0xc000003e;

pub fn install() -> io::Result<()> {
    // Classic BPF, operating on Linux struct seccomp_data. Check the ABI before
    // dispatching on syscall numbers. Reject the alternate x32 syscall table.
    let instruction = |code, k, jt, jf| sock_filter { code, jt, jf, k };
    let load = |offset| {
        instruction(
            (libc::BPF_LD | libc::BPF_W | libc::BPF_ABS) as u16,
            offset,
            0,
            0,
        )
    };
    let ret = |action| instruction(libc::BPF_RET as u16, action, 0, 0);
    let equals = |n, yes, no| instruction((libc::BPF_JMP | libc::BPF_JEQ) as u16, n, yes, no);
    let mut filter = vec![
        load(4),
        equals(ARCH, 1, 0),
        ret(libc::SECCOMP_RET_KILL_PROCESS),
        load(0),
        instruction((libc::BPF_JMP | libc::BPF_JGE) as u16, 0x40000000, 0, 1),
        ret(libc::SECCOMP_RET_KILL_PROCESS),
    ];
    for syscall in [
        libc::SYS_bpf,
        libc::SYS_perf_event_open,
        libc::SYS_userfaultfd,
        libc::SYS_ptrace,
        libc::SYS_process_vm_writev,
        libc::SYS_process_vm_readv,
        libc::SYS_keyctl,
        libc::SYS_add_key,
        libc::SYS_request_key,
        libc::SYS_mount,
        libc::SYS_fsopen,
        libc::SYS_fsconfig,
        libc::SYS_fsmount,
        libc::SYS_fspick,
        libc::SYS_open_tree,
        libc::SYS_move_mount,
        libc::SYS_mount_setattr,
        libc::SYS_pidfd_getfd,
        libc::SYS_kcmp,
        libc::SYS_syslog,
        libc::SYS_fanotify_init,
        libc::SYS_io_uring_setup,
        libc::SYS_io_uring_enter,
        libc::SYS_io_uring_register,
        libc::SYS_umount2,
        libc::SYS_pivot_root,
        libc::SYS_open_by_handle_at,
        libc::SYS_setns,
        libc::SYS_unshare,
        libc::SYS_init_module,
        libc::SYS_finit_module,
        libc::SYS_delete_module,
        libc::SYS_kexec_load,
        libc::SYS_reboot,
        libc::SYS_swapon,
        libc::SYS_swapoff,
    ] {
        filter.push(equals(syscall as u32, 0, 1));
        filter.push(ret(libc::SECCOMP_RET_ERRNO | libc::EPERM as u32));
    }
    // clone3 passes an opaque pointer. Report it unavailable so libc uses
    // clone, whose first argument on both supported ABIs contains the flags.
    let namespaces = libc::CLONE_NEWNS
        | libc::CLONE_NEWCGROUP
        | libc::CLONE_NEWUTS
        | libc::CLONE_NEWIPC
        | libc::CLONE_NEWUSER
        | libc::CLONE_NEWPID
        | libc::CLONE_NEWNET;
    filter.extend([
        equals(libc::SYS_clone3 as u32, 0, 1),
        ret(libc::SECCOMP_RET_ERRNO | libc::ENOSYS as u32),
        equals(libc::SYS_clone as u32, 0, 3),
        load(16),
        instruction(
            (libc::BPF_JMP | libc::BPF_JSET) as u16,
            namespaces as u32,
            0,
            1,
        ),
        ret(libc::SECCOMP_RET_ERRNO | libc::EPERM as u32),
        ret(libc::SECCOMP_RET_ALLOW),
    ]);
    let prog = sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_mut_ptr(),
    };
    // SAFETY: the single-threaded job has dropped privileges and set no_new_privs.
    // Linux copies the program before returning. Preserve stdio only across exec.
    unsafe {
        if libc::syscall(
            libc::SYS_close_range,
            3u32,
            u32::MAX,
            libc::CLOSE_RANGE_CLOEXEC,
        ) != 0
            || libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &prog, 0, 0) != 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}
