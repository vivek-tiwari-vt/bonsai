// Fixed one-vCPU macOS HVF guest. No host directory, network or writable disk.
#include <Hypervisor/Hypervisor.h>
#include <libfdt.h>
#include <err.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdint.h>
#include <time.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

#define CHECK(call)                                                                                \
    do {                                                                                           \
        int r_ = (call);                                                                           \
        if (r_) errx(1, "%s: %#x", #call, r_);                                                     \
    } while (0)
#define RAM 0x40000000
#define SIZE (128 << 20)
#define DTB (RAM + (62 << 20))
#define ROOT (RAM + (64 << 20))
#define RTC 0x09010000
#define UART 0x09000000
#define GIC 0x08000000
#define REDIST 0x080a0000
#define SERIAL_SPI 33
#define NODE(n) CHECK(fdt_begin_node(f, n))
#define END() CHECK(fdt_end_node(f))
#define STR(n, s) CHECK(fdt_property_string(f, n, s))
#define NUM(n, x) CHECK(fdt_property_u32(f, n, x))
#define CELLS(n, ...)                                                                              \
    do {                                                                                           \
        uint32_t a_[] = {__VA_ARGS__};                                                             \
        for (size_t i_ = 0; i_ < sizeof(a_) / 4; i_++)                                             \
            a_[i_] = cpu_to_fdt32(a_[i_]);                                                         \
        CHECK(fdt_property(f, n, a_, sizeof(a_)));                                                 \
    } while (0)

static void tree(void *f, size_t bytes) {
    uint8_t seed[64];
    arc4random_buf(seed, sizeof(seed));
    CHECK(fdt_create(f, 65536));
    CHECK(fdt_finish_reservemap(f));
    NODE("");
    STR("compatible", "linux,dummy-virt");
    NUM("#address-cells", 2);
    NUM("#size-cells", 2);
    NUM("interrupt-parent", 1);
    NODE("chosen");
    STR("bootargs",
        "console=ttyS0,115200 quiet root=/dev/ram0 rootfstype=squashfs ro init=/sbin/agentd "
        "panic=-1 pty.legacy_count=0 bonsai.console=pipe bonsai.max_jobs=8 bonsai.nic=none");
    CHECK(fdt_property_u64(f, "linux,initrd-start", ROOT));
    CHECK(fdt_property_u64(f, "linux,initrd-end", ROOT + bytes));
    CHECK(fdt_property(f, "rng-seed", seed, 56));
    CHECK(fdt_property(f, "kaslr-seed", seed + 56, 8));
    memset_s(seed, sizeof(seed), 0, sizeof(seed));
    END();
    NODE("memory@40000000");
    STR("device_type", "memory");
    CELLS("reg", 0, RAM, 0, SIZE);
    END();
    NODE("cpus");
    NUM("#address-cells", 1);
    NUM("#size-cells", 0);
    NODE("cpu@0");
    STR("device_type", "cpu");
    STR("compatible", "arm,arm-v8");
    NUM("reg", 0);
    STR("enable-method", "psci");
    END();
    END();
    NODE("psci");
    STR("compatible", "arm,psci-0.2");
    STR("method", "hvc");
    END();
    NODE("interrupt-controller@8000000");
    STR("compatible", "arm,gic-v3");
    NUM("phandle", 1);
    NUM("#interrupt-cells", 3);
    CHECK(fdt_property(f, "interrupt-controller", NULL, 0));
    CELLS("reg", 0, GIC, 0, 0x10000, 0, REDIST, 0, 0x20000);
    END();
    NODE("timer");
    STR("compatible", "arm,armv8-timer");
    CELLS("interrupts", 1, 13, 4, 1, 14, 4, 1, 11, 4, 1, 10, 4);
    CHECK(fdt_property(f, "always-on", NULL, 0));
    END();
    NODE("clock");
    STR("compatible", "fixed-clock");
    NUM("phandle", 2);
    NUM("#clock-cells", 0);
    NUM("clock-frequency", 24000000);
    END();
    NODE("rtc@9010000");
    static const char compatible[] = "arm,pl031\0arm,primecell";
    CHECK(fdt_property(f, "compatible", compatible, sizeof(compatible)));
    CELLS("reg", 0, RTC, 0, 0x1000);
    NUM("clocks", 2);
    STR("clock-names", "apb_pclk");
    CELLS("interrupts", 0, 2, 4);
    END();
    NODE("uart@9000000");
    STR("compatible", "ns16550a");
    NUM("clock-frequency", 1843200);
    CELLS("reg", 0, UART, 0, 8);
    CELLS("interrupts", 0, SERIAL_SPI - 32, 4);
    END();
    END();
    CHECK(fdt_finish(f));
}

static size_t load(const char *path, uint8_t *dest, size_t limit) {
    int fd = open(path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK);
    if (fd < 0) err(1, "%s", path);
    struct stat st;
    if (fstat(fd, &st) < 0) err(1, "fstat");
    if (!S_ISREG(st.st_mode) || st.st_size <= 0 || (uint64_t)st.st_size > limit)
        errx(1, "invalid image");
    size_t bytes = st.st_size;
    for (size_t offset = 0; offset < bytes;) {
        ssize_t n = read(fd, dest + offset, bytes - offset);
        if (n < 0 && errno == EINTR) continue;
        if (n < 0) err(1, "image read");
        if (!n) errx(1, "truncated image");
        offset += n;
    }
    close(fd);
    return bytes;
}

static uint64_t little64(const uint8_t *address) {
    uint64_t value;
    memcpy(&value, address, sizeof(value));
    return value; // Apple Silicon is little endian.
}

// A single bounded RX queue provides backpressure to the serial client.
// Hold lock for both the interrupt cause update and GIC level change.
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t empty = PTHREAD_COND_INITIALIZER;
static uint8_t input[4096], port[8], divisor[2];
static size_t pos, filled;
static bool tx_pending;

static uint8_t cause(void) {
    if (pos < filled && (port[1] & 1)) return 4;
    if (tx_pending && (port[1] & 2)) return 2;
    return 1;
}
static void irq(void) {
    // Both callers hold lock. Level interrupts need a GIC update only on change.
    static bool asserted;
    bool next = cause() != 1;
    if (next != asserted) {
        CHECK(hv_gic_set_spi(SERIAL_SPI, next));
        asserted = next;
    }
}
static void *reader(void *arg) {
    (void)arg;
    uint8_t buf[sizeof(input)];
    for (;;) {
        ssize_t n = read(0, buf, sizeof(buf));
        if (n < 0 && errno == EINTR) continue;
        if (n < 0) err(1, "stdin");
        if (!n) _exit(0); // The serial client owns this disposable VM.
        CHECK(pthread_mutex_lock(&lock));
        while (pos < filled)
            CHECK(pthread_cond_wait(&empty, &lock));
        memcpy(input, buf, n);
        pos = 0;
        filled = n;
        irq();
        CHECK(pthread_mutex_unlock(&lock));
    }
}

// The kernel uses the 8250 byte registers and THRE interrupts, no DMA.
static uint8_t serial(unsigned reg, bool store, uint8_t value) {
    CHECK(pthread_mutex_lock(&lock));
    if (reg < 2 && (port[3] & 0x80)) {
        if (store)
            divisor[reg] = value;
        else
            value = divisor[reg];
    } else if (store) {
        if (reg == 0) {
            if (write(1, &value, 1) != 1) err(1, "serial");
            tx_pending = true;
        } else {
            if (reg == 1 && (value & 2) && !(port[1] & 2)) tx_pending = true;
            port[reg] = value;
        }
    } else
        switch (reg) {
        case 0:
            value = pos < filled ? input[pos++] : 0;
            if (pos == filled) CHECK(pthread_cond_signal(&empty));
            break;
        case 2:
            value = cause();
            if (value == 2) tx_pending = false;
            break;
        case 5:
            value = 0x60 | (pos < filled);
            break;
        case 6:
            value = (port[4] & 16) ? 0x90 : 0xb0;
            break;
        default:
            value = port[reg];
        }
    irq();
    CHECK(pthread_mutex_unlock(&lock));
    return value;
}

// PL031 time is host UTC. Guest writes never adjust the host clock.
static uint32_t rtc(unsigned offset) {
    static const uint8_t id[] = {0x31, 0x10, 4, 0, 0x0d, 0xf0, 5, 0xb1};
    if (offset >= 0xfe0) return id[(offset - 0xfe0) / 4];
    if (offset == 0) return (uint32_t)time(NULL);
    return offset == 12;
}

static void marker(const char *s) {
    if (getenv("BONSAI_BOOT_TRACE")) {
        puts(s);
        fflush(stdout);
    }
}

struct kernel_image {
    uint8_t *mem;
    const char *path;
};

static void *load_kernel(void *opaque) {
    const struct kernel_image *kernel = opaque;
    uint8_t *mem = kernel->mem;
    // An uncompressed arm64 Image starts at RAM and may reserve additional BSS.
    size_t length = load(kernel->path, mem, DTB - RAM);
    if (length < 64 || memcmp(mem + 56, "ARM\x64", 4) || little64(mem + 8) ||
        little64(mem + 16) < length || little64(mem + 16) > DTB - RAM)
        errx(1, "invalid kernel");
    return NULL;
}

static void load_root(uint8_t *mem, const char *path) {
    uint8_t *root = mem + (ROOT - RAM);
    size_t bytes = load(path, root, 4 << 20); // kernel/ram.config
    if (bytes < 96 || memcmp(root, "hsqs", 4) || little64(root + 40) < 96 ||
        little64(root + 40) > bytes)
        errx(1, "invalid root");
    tree(mem + (DTB - RAM), bytes);
}

int main(int argc, char **argv) {
    // Same monotonic clock as the launcher. Capture before stdio or HVF setup.
    uint64_t entry = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
    if (getenv("BONSAI_BOOT_TRACE")) {
        uint64_t cpu = clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID);
        fprintf(stderr, "hvf_entry_ns=%llu hvf_cpu_ns=%llu\n",
                (unsigned long long)entry, (unsigned long long)cpu);
    }
    marker("BONSAI_VMM_MAIN");
    if (argc != 3) errx(1, "usage: hvf KERNEL ROOTFS");
    CHECK(pthread_set_qos_class_self_np(QOS_CLASS_USER_INITIATED, 0));
    uint8_t *mem = mmap(NULL, SIZE, PROT_READ | PROT_WRITE, MAP_ANON | MAP_PRIVATE, -1, 0);
    if (mem == MAP_FAILED) err(1, "mmap");
    // Overlap cold file reads with HVF setup. Unvalidated RAM stays unmapped.
    struct kernel_image kernel = {mem, argv[1]};
    pthread_t loader;
    CHECK(pthread_create(&loader, NULL, load_kernel, &kernel));
    CHECK(hv_vm_create(NULL));
    hv_gic_config_t gic = hv_gic_config_create();
    CHECK(hv_gic_config_set_distributor_base(gic, GIC));
    CHECK(hv_gic_config_set_redistributor_base(gic, REDIST));
    CHECK(hv_gic_create(gic));
    os_release(gic);
    // DTB and root lie beyond the kernel's hard limit. Fill them while
    // the other thread reads the kernel, then validate both before mapping.
    load_root(mem, argv[2]);
    CHECK(pthread_join(loader, NULL));
    CHECK(hv_vm_map(mem, RAM, SIZE, HV_MEMORY_READ | HV_MEMORY_WRITE | HV_MEMORY_EXEC));
    hv_vcpu_t cpu;
    hv_vcpu_exit_t *state;
    CHECK(hv_vcpu_create(&cpu, &state, NULL));
    CHECK(hv_vcpu_set_sys_reg(cpu, HV_SYS_REG_MPIDR_EL1, 0x80000000));
    CHECK(hv_vcpu_set_reg(cpu, HV_REG_PC, RAM));
    CHECK(hv_vcpu_set_reg(cpu, HV_REG_CPSR, 0x3c5));
    CHECK(hv_vcpu_set_reg(cpu, HV_REG_X0, DTB));
    pthread_t reader_thread;
    CHECK(pthread_create(&reader_thread, NULL, reader, NULL));
    marker("BONSAI_VMM_INIT");
    for (;;) {
        CHECK(hv_vcpu_run(cpu));
        if (state->reason == HV_EXIT_REASON_CANCELED) continue;
        if (state->reason != HV_EXIT_REASON_EXCEPTION) errx(1, "HVF exit %u", state->reason);
        uint64_t esr = state->exception.syndrome, address = state->exception.physical_address;
        uint64_t pc, value = 0;
        CHECK(hv_vcpu_get_reg(cpu, HV_REG_PC, &pc));
        switch (esr >> 26) {
        case 0x16: // HVC already advanced PC. Support PSCI v0.2, shutdown and reset.
            CHECK(hv_vcpu_get_reg(cpu, HV_REG_X0, &value));
            if (value == 0x84000008 || value == 0x84000009) return 0;
            CHECK(hv_vcpu_set_reg(cpu, HV_REG_X0, value == 0x84000000 ? 2 : UINT64_MAX));
            continue;
        case 0x24: { // Only accept decoded scalar MMIO in the two fixed windows.
            bool store = (esr >> 6) & 1;
            unsigned reg = (esr >> 16) & 31;
            if (address >= RTC && address < RTC + 0x1000 && !(address & 3) && (esr & (1 << 24)) &&
                ((esr >> 22) & 3) == 2) {
                if (!store && reg != 31)
                    CHECK(hv_vcpu_set_reg(cpu, HV_REG_X0 + reg, rtc(address - RTC)));
                break;
            }
            if (address < UART || address >= UART + 8 || !(esr & (1 << 24)) || ((esr >> 22) & 3))
                errx(1, "invalid MMIO %llx %llx", esr, address);
            if (store && reg != 31) CHECK(hv_vcpu_get_reg(cpu, HV_REG_X0 + reg, &value));
            value = serial(address - UART, store, value);
            if (!store && reg != 31) CHECK(hv_vcpu_set_reg(cpu, HV_REG_X0 + reg, value));
            break;
        }
        case 0x18:
            // Linux clears debug OS locks at boot. This platform exposes no debugger.
            if (esr != 0x622807e6 && esr != 0x622807e0) errx(1, "sysreg %llx", esr);
            break;
        case 1:
            break; // Trapped WFE/WFI is a hint.
        default:
            errx(1, "exception %llx pc %llx", esr, pc);
        }
        CHECK(hv_vcpu_set_reg(cpu, HV_REG_PC, pc + 4));
    }
}
