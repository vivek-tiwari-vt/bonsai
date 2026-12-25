// Installed after dropping seat privileges and before the first user process.
#define _GNU_SOURCE
#include <errno.h>
#include <sched.h>
#include <seccomp.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <unistd.h>

int main(int argc, char **argv) {
    const uint32_t deny = SCMP_ACT_ERRNO(EPERM);
    const int blocked[] = {
        SCMP_SYS(unshare), SCMP_SYS(setns), SCMP_SYS(mount), SCMP_SYS(umount2),
        SCMP_SYS(move_mount), SCMP_SYS(open_tree), SCMP_SYS(mount_setattr),
        SCMP_SYS(fsopen), SCMP_SYS(fsconfig), SCMP_SYS(fsmount), SCMP_SYS(fspick),
        SCMP_SYS(pivot_root), SCMP_SYS(open_by_handle_at), SCMP_SYS(pidfd_getfd),
        SCMP_SYS(ptrace), SCMP_SYS(process_vm_readv), SCMP_SYS(process_vm_writev),
        SCMP_SYS(kcmp), SCMP_SYS(bpf), SCMP_SYS(perf_event_open), SCMP_SYS(syslog),
        SCMP_SYS(userfaultfd), SCMP_SYS(fanotify_init), SCMP_SYS(keyctl),
        SCMP_SYS(add_key), SCMP_SYS(request_key), SCMP_SYS(io_uring_setup),
        SCMP_SYS(io_uring_enter), SCMP_SYS(io_uring_register)
    };
    const unsigned namespaces[] = {
        CLONE_NEWNS, CLONE_NEWCGROUP, CLONE_NEWUTS, CLONE_NEWIPC,
        CLONE_NEWUSER, CLONE_NEWPID, CLONE_NEWNET
    };
    if (argc < 2 || (getuid() != 1001 && getuid() != 1002) || geteuid() != getuid() ||
        prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0)) return 125;
    scmp_filter_ctx ctx = seccomp_init(SCMP_ACT_ALLOW);
    if (!ctx) return 125;
    for (size_t i = 0; i < sizeof(blocked)/sizeof(blocked[0]); i++)
        if (seccomp_rule_add(ctx, deny, blocked[i], 0)) return 125;
    for (size_t i = 0; i < sizeof(namespaces)/sizeof(namespaces[0]); i++)
        if (seccomp_rule_add(ctx, deny, SCMP_SYS(clone), 1,
                SCMP_A0(SCMP_CMP_MASKED_EQ, namespaces[i], namespaces[i]))) return 125;
    // Keep local Wayland and D-Bus IPC, plus kernel device discovery for DRM.
    for (int family = 0; family < AF_NETLINK; family++)
        if (family != AF_UNIX && seccomp_rule_add(ctx, deny, SCMP_SYS(socket), 1,
                SCMP_A0(SCMP_CMP_EQ, family))) return 125;
    if (seccomp_rule_add(ctx, deny, SCMP_SYS(socket), 1,
                         SCMP_A0(SCMP_CMP_GT, AF_NETLINK)) ||
        seccomp_rule_add(ctx, deny, SCMP_SYS(socketpair), 1,
                         SCMP_A0(SCMP_CMP_NE, AF_UNIX)) ||
        seccomp_rule_add(ctx, SCMP_ACT_ERRNO(ENOSYS), SCMP_SYS(clone3), 0) ||
        seccomp_load(ctx)) return 125;
    seccomp_release(ctx);
    if (socket(AF_INET, SOCK_STREAM, 0) != -1 || errno != EPERM ||
        socket(AF_INET6, SOCK_STREAM, 0) != -1 || errno != EPERM ||
        unshare(0) != -1 || errno != EPERM) return 125;
    execvp(argv[1], argv + 1);
    return 126;
}
