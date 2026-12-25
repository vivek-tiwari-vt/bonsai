// Fixed-width record shared by both sides of the BPF ring buffer.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Event {
    pub time_ns: u64,
    pub cgroup: u64,
    pub pid: u32,
    pub tid: u32,
    pub kind: u32,
    pub flags: u32,
    pub comm: [u8; 16],
    pub data: [u8; 128],
}
