// Required ELF dependency of each packaged Glycin helper. After dynamic linking
// the decoder needs inherited descriptors, memory and threads, never a new path.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <linux/landlock.h>
#include <sched.h>
#include <seccomp.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <unistd.h>

static void cap(int resource, rlim_t maximum) {
    struct rlimit limit;
    if (getrlimit(resource, &limit)) _exit(125);
    if (limit.rlim_cur > maximum) limit.rlim_cur = maximum;
    limit.rlim_max = limit.rlim_cur;
    if (setrlimit(resource, &limit)) _exit(125);
}

static void keep_channel(void) {
    // musl constructors receive no argv. The packaged Glycin ABI passes one
    // --dbus-fd number, which can vary across applications and launches.
    int cmd = open("/proc/self/cmdline", O_RDONLY | O_CLOEXEC);
    if (cmd < 0) _exit(125);
    char arg[128];
    ssize_t count = read(cmd, arg, sizeof(arg));
    if (close(cmd) || count <= 0 || count >= (ssize_t)sizeof(arg) || arg[count-1]) _exit(125);
    size_t n = count;
    size_t offset = strlen(arg) + 1;
    if (offset + sizeof("--dbus-fd") + 1 >= n || strcmp(arg + offset, "--dbus-fd")) _exit(125);
    unsigned rpc = 0;
    for (size_t i = offset + sizeof("--dbus-fd"); i < n-1; i++) {
        if (arg[i] < '0' || arg[i] > '9' || rpc > (INT_MAX - 9) / 10) _exit(125);
        rpc = rpc * 10 + (arg[i] - '0');
    }
    struct sockaddr_storage addr;
    socklen_t addrlen = sizeof(addr);
    struct ucred peer;
    socklen_t length = sizeof(peer);
    if (rpc < 3 || getpeername(rpc, (struct sockaddr *)&addr, &addrlen) ||
        addr.ss_family != AF_UNIX || getsockopt(rpc, SOL_SOCKET, SO_PEERCRED, &peer, &length) ||
        length != sizeof(peer) || peer.uid != geteuid() || peer.pid <= 0) _exit(125);
    // Landlock preserves open files. Keep only the authenticated channel.
    int nullfd = open("/dev/null", O_RDWR | O_NOFOLLOW);
    for (int fd = 0; fd < 3; fd++)
        if (dup2(nullfd, fd) < 0) _exit(125);
    if ((rpc > 3 && syscall(SYS_close_range, 3u, rpc-1, 0)) ||
        syscall(SYS_close_range, rpc+1, ~0u, 0)) _exit(125);
}

static void restrict_decoder(void) {
    if (!geteuid() ||
        prctl(PR_SET_DUMPABLE, 0, 0, 0, 0) ||
        prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0)) _exit(125);
    keep_channel();
    cap(RLIMIT_CORE, 0);
    cap(RLIMIT_NOFILE, 64);
    cap(RLIMIT_AS, 512UL << 20);
    cap(RLIMIT_FSIZE, 128UL << 20);
    cap(RLIMIT_CPU, 10);

    // Empty allowlist covering every filesystem right through Landlock ABI 5.
    // Both supported kernels implement this ABI. Never downgrade on error.
    const struct landlock_ruleset_attr rules = {
        .handled_access_fs = (LANDLOCK_ACCESS_FS_IOCTL_DEV << 1) - 1,
        .handled_access_net = LANDLOCK_ACCESS_NET_BIND_TCP | LANDLOCK_ACCESS_NET_CONNECT_TCP,
    };
    int fd = syscall(SYS_landlock_create_ruleset, &rules, sizeof(rules), 0);
    if (fd < 0 || syscall(SYS_landlock_restrict_self, fd, 0) || close(fd) ||
        open("/etc/passwd", O_RDONLY) != -1 || errno != EACCES) _exit(125);
}

__attribute__((constructor)) static void guard_decoder(void) {
    restrict_decoder();
    static const int allowed[] = {
        SCMP_SYS(read), SCMP_SYS(write), SCMP_SYS(readv), SCMP_SYS(writev),
        SCMP_SYS(pread64), SCMP_SYS(pwrite64), SCMP_SYS(lseek), SCMP_SYS(close),
        SCMP_SYS(dup), SCMP_SYS(dup3), SCMP_SYS(fcntl), SCMP_SYS(fstat),
        SCMP_SYS(ftruncate), SCMP_SYS(memfd_create),
        SCMP_SYS(munmap), SCMP_SYS(mremap), SCMP_SYS(madvise),
        SCMP_SYS(brk), SCMP_SYS(futex), SCMP_SYS(set_tid_address),
        SCMP_SYS(set_robust_list), SCMP_SYS(getpid), SCMP_SYS(gettid),
        SCMP_SYS(getuid), SCMP_SYS(geteuid), SCMP_SYS(getgid), SCMP_SYS(getegid),
        SCMP_SYS(rt_sigaction), SCMP_SYS(rt_sigprocmask), SCMP_SYS(rt_sigreturn),
        SCMP_SYS(sigaltstack), SCMP_SYS(restart_syscall), SCMP_SYS(sched_yield),
        SCMP_SYS(sched_getaffinity), SCMP_SYS(clock_gettime), SCMP_SYS(clock_nanosleep),
        SCMP_SYS(nanosleep), SCMP_SYS(gettimeofday), SCMP_SYS(getrandom),
        SCMP_SYS(eventfd2), SCMP_SYS(pipe2), SCMP_SYS(ppoll), SCMP_SYS(pselect6),
        SCMP_SYS(epoll_create1), SCMP_SYS(epoll_ctl), SCMP_SYS(epoll_pwait),
        SCMP_SYS(recvmsg), SCMP_SYS(sendmsg), SCMP_SYS(recvfrom), SCMP_SYS(sendto),
        SCMP_SYS(getsockopt), SCMP_SYS(setsockopt), SCMP_SYS(getsockname),
        SCMP_SYS(getpeername), SCMP_SYS(shutdown), SCMP_SYS(exit), SCMP_SYS(exit_group),
#ifdef __x86_64__
        SCMP_SYS(poll), SCMP_SYS(epoll_wait), SCMP_SYS(dup2),
#endif
    };
    scmp_filter_ctx ctx = seccomp_init(SCMP_ACT_ERRNO(EPERM));
    if (!ctx || seccomp_attr_set(ctx, SCMP_FLTATR_CTL_TSYNC, 1)) _exit(125);
    for (size_t i = 0; i < sizeof(allowed)/sizeof(allowed[0]); i++)
        if (seccomp_rule_add(ctx, SCMP_ACT_ALLOW, allowed[i], 0)) _exit(125);
    // Glycin makes its inherited D-Bus socket nonblocking before decoding.
    const unsigned threads = CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND | CLONE_THREAD;
    const unsigned optional = CLONE_SYSVSEM | CLONE_SETTLS | CLONE_PARENT_SETTID |
        CLONE_CHILD_SETTID | CLONE_CHILD_CLEARTID | CLONE_DETACHED;
    if (seccomp_rule_add(ctx, SCMP_ACT_ALLOW, SCMP_SYS(mmap), 1,
                         SCMP_A2(SCMP_CMP_MASKED_EQ, PROT_EXEC, 0)) ||
        seccomp_rule_add(ctx, SCMP_ACT_ALLOW, SCMP_SYS(mprotect), 1,
                         SCMP_A2(SCMP_CMP_MASKED_EQ, PROT_EXEC, 0)) ||
        seccomp_rule_add(ctx, SCMP_ACT_ALLOW, SCMP_SYS(ioctl), 1,
                         SCMP_A1(SCMP_CMP_EQ, FIONBIO)) ||
        seccomp_rule_add(ctx, SCMP_ACT_ALLOW, SCMP_SYS(clone), 1,
                         SCMP_A0(SCMP_CMP_MASKED_EQ, ~((uint64_t)optional), threads)) ||
        seccomp_rule_add(ctx, SCMP_ACT_ERRNO(ENOSYS), SCMP_SYS(clone3), 0) ||
        seccomp_rule_add(ctx, SCMP_ACT_ALLOW, SCMP_SYS(prctl), 1,
                         SCMP_A0(SCMP_CMP_EQ, PR_SET_NAME)) ||
        seccomp_load(ctx)) _exit(125);
    seccomp_release(ctx);
    // Check the live filter. A nonexistent target would return ENOENT without it.
    char *const empty[] = { NULL };
    if (open("/etc/passwd", O_RDONLY) != -1 || errno != EPERM ||
        socket(AF_INET, SOCK_STREAM, 0) != -1 || errno != EPERM ||
        // Check kernel errno directly, before libc can translate mapping errors.
        syscall(SYS_mmap, NULL, 4096, PROT_EXEC, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0) != -1 ||
        errno != EPERM || syscall(SYS_mprotect, NULL, 4096, PROT_EXEC) != -1 || errno != EPERM ||
        execve("/.bonsai-guard-check", empty, empty) != -1 || errno != EPERM) _exit(125);
}
