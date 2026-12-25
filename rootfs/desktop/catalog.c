// Only this supervisor sets up namespaces. Neither the compositor nor the
// applications need namespace syscalls, setuid binaries or user namespaces.
#define _GNU_SOURCE
#include <err.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/sysmacros.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

static const struct sockaddr_un endpoint = {.sun_family=AF_UNIX, .sun_path="/run/catalog"};
static const char *const apps[] = {"bonsai-terminal", "bonsai-editor", "bonsai-browser"};
#define COUNT (sizeof(apps)/sizeof(apps[0]))
#define CHECK(call) do { if ((call) < 0) err(125, "%s", #call); } while (0)

static void widget_path(char *path, int pid) {
    snprintf(path, 64, "/run/editor-%d", pid);
}

static int launch(void *arg) {
    int app = *(unsigned char *)arg;
    // Keep the supervisor's launch sockets out of every child, including the
    // setup phase. A separate session drops any inherited controlling tty.
    CHECK(setsid());
    CHECK(syscall(SYS_close_range, 3u, ~0u, 0));
    // Before replacing procfs this reports the PID Niri sees for the app.
    char outer[32] = {0};
    CHECK(readlink("/proc/self", outer, sizeof(outer)-1));
    if (getpid() != 1 || atoi(outer) < 2) return 125;
    if (app == 1) {
        struct sockaddr_un addr = {.sun_family=AF_UNIX};
        widget_path(addr.sun_path, atoi(outer));
        int fd = socket(AF_UNIX, SOCK_STREAM, 0);
        CHECK(bind(fd, (struct sockaddr *)&addr, sizeof(addr)));
        CHECK(chown(addr.sun_path, 1001, 1001));
        CHECK(listen(fd, 4));
        CHECK(dup2(fd, 3));
        if (fd != 3) close(fd);
    }
    const unsigned safe = MS_NOSUID|MS_NOEXEC|MS_NODEV;
    CHECK(mount(NULL, "/", NULL, MS_PRIVATE|MS_REC, NULL));
    CHECK(mount("proc", "/proc", "proc", safe|MS_RDONLY, NULL));
    CHECK(mount("tmpfs", "/sys", "tmpfs", safe|MS_RDONLY, "mode=0555"));
    CHECK(mount("tmpfs", "/tmp", "tmpfs", safe, "mode=1777,size=64m"));
    CHECK(mount("tmpfs", "/dev", "tmpfs", MS_NOSUID|MS_NOEXEC, "mode=0755,size=1m"));
    umask(0);
    CHECK(mknod("/dev/null", S_IFCHR|0666, makedev(1,3)));
    CHECK(mknod("/dev/zero", S_IFCHR|0666, makedev(1,5)));
    CHECK(mknod("/dev/random", S_IFCHR|0666, makedev(1,8)));
    CHECK(mknod("/dev/urandom", S_IFCHR|0666, makedev(1,9)));
    CHECK(mknod("/dev/tty", S_IFCHR|0666, makedev(5,0)));
    CHECK(mkdir("/dev/pts", 0755));
    CHECK(mount("devpts", "/dev/pts", "devpts", MS_NOSUID|MS_NOEXEC,
                "newinstance,ptmxmode=0666,mode=0600"));
    CHECK(symlink("pts/ptmx", "/dev/ptmx"));
    CHECK(mkdir("/dev/shm", 01777));
    CHECK(mount("tmpfs", "/dev/shm", "tmpfs", safe, "mode=1777,size=64m"));

    const char *display = access("/usr/bin/niri", X_OK) ? "/run/user/bonsai" : "/run/user/wayland-1";
    int pinned = open(display, O_PATH|O_CLOEXEC|O_NOFOLLOW);
    struct stat st;
    CHECK(fstat(pinned, &st));
    if (!S_ISSOCK(st.st_mode) || st.st_uid != 1001 || st.st_nlink != 1) return 125;
    char source[64];
    snprintf(source, sizeof(source), "/proc/self/fd/%d", pinned);
    CHECK(mount("tmpfs", "/run", "tmpfs", safe, "mode=0755,size=64m"));
    CHECK(mkdir("/run/user", 0700));
    CHECK(mkdir("/run/user/home", 0700));
    const char *socket_path = "/run/user/wayland-0";
    CHECK(close(creat(socket_path, 0600)));
    CHECK(mount(source, socket_path, NULL, MS_BIND, NULL));
    // agentd's branch-only display sharing uses the same display group.
    CHECK(chown(socket_path, -1, 1000));
    CHECK(chmod(socket_path, 0770));
    CHECK(chown("/run/user", 1002, 1000));
    CHECK(chown("/run/user/home", 1002, 1000));
    CHECK(chdir("/run/user/home"));
    umask(0077);
    CHECK(clearenv());
    CHECK(setenv("PATH", "/usr/bin:/bin:/sbin", 1));
    CHECK(setenv("XDG_RUNTIME_DIR", "/run/user", 1));
    CHECK(setenv("WAYLAND_DISPLAY", "wayland-0", 1));
    CHECK(setenv("HOME", "/run/user/home", 1));
    CHECK(setenv("LIBGL_ALWAYS_SOFTWARE", "1", 1));
    // UID 1002 is reserved for catalog processes and their threads.
    const struct rlimit tasks = {256, 256};
    CHECK(setrlimit(RLIMIT_NPROC, &tasks));
    // No access to the supervisor log, console or mount descriptors.
    int nullfd = open("/dev/null", O_RDWR);
    CHECK(dup2(nullfd, 0));
    CHECK(dup2(nullfd, 1));
    CHECK(dup2(nullfd, 2));
    CHECK(syscall(SYS_close_range, app == 1 ? 4u : 3u, ~0u, 0));
    // A private bus exists only in this editor. FD 3 goes to its helper alone.
    static const char *const commands[] = {
        "exec foot",
        "export DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/bus; "
        "dbus-daemon --session --fork --address=\"$DBUS_SESSION_BUS_ADDRESS\" 3>&-; "
        "bonsai-widget & exec 3>&-; exec mousepad",
        "exec netsurf-gtk3 about:blank"
    };
    CHECK(execl("/sbin/su-exec", "su-exec", "1002:1000", "/usr/bin/bonsai-session-guard",
                "/bin/sh", "-ec", commands[app], (char *)NULL));
    return 125;
}

int main(int argc, char **argv) {
    if (argc != 1) return 2;
    const char *name = strrchr(argv[0], '/');
    name = name ? name+1 : argv[0];
    int fd = socket(AF_UNIX, SOCK_SEQPACKET|SOCK_CLOEXEC, 0);
    for (unsigned char app = 0; app < COUNT; app++) {
        if (strcmp(name, apps[app])) continue;
        CHECK(connect(fd, (const struct sockaddr *)&endpoint, sizeof(endpoint)));
        return send(fd, &app, 1, MSG_NOSIGNAL) == 1 ? 0 : 1;
    }
    if (getuid() != 0 || strcmp(name, "bonsai-catalog")) return 125;
    umask(0177);
    CHECK(bind(fd, (const struct sockaddr *)&endpoint, sizeof(endpoint)));
    CHECK(chown(endpoint.sun_path, 1001, 1001));
    CHECK(listen(fd, 8));
    static unsigned char stack[65536];
    int active = 0;
    for (;;) {
        int pid;
        while ((pid = waitpid(-1, NULL, WNOHANG)) > 0) {
            char path[64];
            widget_path(path, pid);
            unlink(path);
            active--;
        }
        struct pollfd ready = {.fd=fd, .events=POLLIN};
        if (poll(&ready, 1, active ? 500 : -1) <= 0) continue;
        int client = accept4(fd, NULL, NULL, SOCK_CLOEXEC);
        if (client < 0) continue;
        struct ucred cred;
        socklen_t len = sizeof(cred);
        unsigned char app;
        ready.fd = client;
        if (active < 32 && !getsockopt(client, SOL_SOCKET, SO_PEERCRED, &cred, &len) &&
            len == sizeof(cred) && cred.uid == 1001 && poll(&ready, 1, 200) > 0 &&
            recv(client, &app, 1, MSG_TRUNC) == 1 && app < COUNT) {
            int flags = CLONE_NEWNS|CLONE_NEWPID|CLONE_NEWIPC|CLONE_NEWNET|SIGCHLD;
            if (clone(launch, stack+sizeof(stack), flags, &app) > 0) active++;
            else warn("catalog namespaces");
        }
        close(client);
    }
}
