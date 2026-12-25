//! Opt-in supervised budgets. A tripped job stays frozen until explicitly acknowledged.
use serde_json::Value;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Stream {
    pub tail: Vec<u8>,
    bytes: u64,
    line: Vec<u8>,
    previous: Vec<u8>,
    consecutive: u64,
    repeated: bool,
}

impl Stream {
    pub fn push(&mut self, bytes: &[u8], repeat: u64) {
        self.tail.extend_from_slice(bytes);
        let skip = self.tail.len().saturating_sub(super::CAP);
        self.tail.drain(..skip);
        self.bytes = self.bytes.saturating_add(bytes.len() as u64);
        if repeat == 0 || self.repeated {
            return;
        }
        // Bound partial lines even when a process emits an endless binary stream.
        const MAX: usize = 1024;
        for &byte in bytes {
            if byte != b'\n' {
                if self.line.len() <= MAX {
                    self.line.push(byte);
                }
            } else {
                if self.line.is_empty() || self.line.len() > MAX {
                    self.previous.clear();
                    self.consecutive = 0;
                } else if self.line == self.previous {
                    self.consecutive += 1;
                    if self.consecutive >= repeat {
                        self.repeated = true;
                        break;
                    }
                } else {
                    std::mem::swap(&mut self.previous, &mut self.line);
                    self.consecutive = 1;
                }
                self.line.clear();
            }
        }
    }

    pub fn reset(&mut self) {
        let tail = std::mem::take(&mut self.tail);
        *self = Self {
            tail,
            ..Self::default()
        };
    }
}

pub(super) struct Breaker {
    start: Instant,
    wall: Option<Duration>,
    output: Option<u64>,
    pub repeat: u64,
    pub reason: Option<&'static str>,
}

impl Breaker {
    pub fn new(args: &Value) -> Self {
        Self {
            start: Instant::now(),
            wall: args["wall_ms"].as_u64().map(Duration::from_millis),
            output: args["output_bytes"].as_u64(),
            repeat: args["repeat_lines"].as_u64().unwrap_or(0),
            reason: None,
        }
    }

    pub fn check(&mut self, now: Instant, out: &super::Output, err: &super::Output) {
        if self.reason.is_some() {
            return;
        }
        if self
            .wall
            .is_some_and(|limit| now.saturating_duration_since(self.start) >= limit)
        {
            self.reason = Some("wall_ms");
        } else if self.output.is_some() || self.repeat > 0 {
            let a = out.lock().unwrap();
            let b = err.lock().unwrap();
            if self
                .output
                .is_some_and(|limit| a.bytes.saturating_add(b.bytes) >= limit)
            {
                self.reason = Some("output_bytes");
            } else if a.repeated || b.repeated {
                self.reason = Some("repeat_lines");
            }
        }
    }

    pub fn reset(&mut self) {
        self.start = Instant::now();
        self.reason = None;
    }
}

#[test]
fn repeated_output_spans_reads_and_resets() {
    let mut stream = Stream::default();
    stream.push(b"abc\nab", 3);
    stream.push(b"c\nabc\nother\n", 3);
    assert!(stream.repeated);
    stream.reset();
    assert_eq!(stream.tail, b"abc\nabc\nabc\nother\n");
    stream.push(&[1; 12000], 2);
    stream.push(b"\n\n\nabc\n", 2);
    assert!(!stream.repeated);
    assert_eq!(stream.tail.len(), super::CAP);
}
