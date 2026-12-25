#![no_std]
#![no_main]
mod event;

use aya_ebpf::{
    EbpfContext,
    helpers::{
        bpf_get_current_cgroup_id, bpf_ktime_get_ns, bpf_probe_read_user_buf,
        bpf_probe_read_user_str_bytes,
    },
    macros::{map, tracepoint},
    maps::{PerCpuArray, RingBuf},
    programs::TracePointContext,
};
use event::Event;

#[map]
static EVENTS: RingBuf = RingBuf::with_byte_size(
    if cfg!(feature = "large-ring") {
        2 * 1024 * 1024
    } else {
        256 * 1024
    },
    0,
);

#[map]
static LOST: PerCpuArray<u64> = PerCpuArray::with_max_entries(1, 0);

#[inline(always)]
fn emit(ctx: TracePointContext, kind: u32, offset: usize) -> u32 {
    if ctx.uid() != 1000 {
        return 0;
    }
    // SAFETY: these helpers take no pointers. Reads below use the kernel's checked helpers.
    let (time_ns, cgroup) = unsafe { (bpf_ktime_get_ns(), bpf_get_current_cgroup_id()) };
    let mut event = Event {
        time_ns,
        cgroup,
        pid: ctx.tgid(),
        tid: ctx.pid(),
        kind,
        flags: 0,
        comm: ctx.command().unwrap_or_default(),
        data: [0; 128],
    };
    // Linux 64-bit sys_enter tracepoints have a 16-byte header and 8-byte arguments.
    unsafe {
        if kind == 5 {
            // sched_process_fork records child_pid after two 16-byte task names and parent_pid.
            event.flags = ctx.read_at::<u32>(44).unwrap_or_default();
        } else {
            let address = ctx.read_at::<u64>(offset).unwrap_or_default() as *const u8;
            if kind == 4 {
                let len = ctx.read_at::<u32>(32).unwrap_or_default();
                if len >= 28 {
                    let _ = bpf_probe_read_user_buf(address, &mut event.data[..28]);
                } else if len >= 16 {
                    let _ = bpf_probe_read_user_buf(address, &mut event.data[..16]);
                }
            } else {
                let _ = bpf_probe_read_user_str_bytes(address, &mut event.data);
                if kind == 2 {
                    event.flags = ctx.read_at::<u32>(32).unwrap_or_default();
                }
            }
        }
    }
    if EVENTS.output(&event, 0).is_err() {
        if let Some(count) = LOST.get_ptr_mut(0) {
            // SAFETY: the map provides a CPU-local, aligned slot for this hook.
            unsafe { *count = (*count).wrapping_add(1) };
        }
    }
    0
}

#[tracepoint]
pub fn exec(ctx: TracePointContext) -> u32 {
    emit(ctx, 1, 16)
}
#[tracepoint]
pub fn open(ctx: TracePointContext) -> u32 {
    emit(ctx, 2, 24)
}
#[tracepoint]
pub fn unlink(ctx: TracePointContext) -> u32 {
    emit(ctx, 3, 24)
}
#[tracepoint]
pub fn connect(ctx: TracePointContext) -> u32 {
    emit(ctx, 4, 24)
}
#[tracepoint]
pub fn fork(ctx: TracePointContext) -> u32 {
    emit(ctx, 5, 0)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

// Block direct Internet sockets even if a future guest profile adds a network route.
// The supervisor's host broker uses AF_UNIX, outside these IPv4/IPv6 hooks.
#[aya_ebpf::macros::cgroup_sock_addr(connect4)]
pub fn guard4(ctx: aya_ebpf::programs::SockAddrContext) -> i32 {
    i32::from(ctx.uid() != 1000)
}
#[aya_ebpf::macros::cgroup_sock_addr(connect6)]
pub fn guard6(ctx: aya_ebpf::programs::SockAddrContext) -> i32 {
    i32::from(ctx.uid() != 1000)
}
#[aya_ebpf::macros::cgroup_sock_addr(sendmsg4)]
pub fn udp4(ctx: aya_ebpf::programs::SockAddrContext) -> i32 {
    i32::from(ctx.uid() != 1000)
}
#[aya_ebpf::macros::cgroup_sock_addr(sendmsg6)]
pub fn udp6(ctx: aya_ebpf::programs::SockAddrContext) -> i32 {
    i32::from(ctx.uid() != 1000)
}
