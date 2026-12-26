//! ARM64 admission runs in PID 1 before mounting workspace disks or spawning services.
use std::fs;
use std::io::{self, Error};

fn trusted_fixture(args: &str) -> io::Result<bool> {
    let mut fixture = false;
    let mut kernel = true;
    for arg in args.split_ascii_whitespace() {
        if arg == "--" {
            kernel = false;
        } else if arg.contains("bonsai.trusted_fixture") {
            // A value inside a quoted kernel option is not a separate flag.
            if !kernel || fixture || args.contains('"') || arg != "bonsai.trusted_fixture=1" {
                return Err(Error::other("invalid or repeated trusted fixture option"));
            }
            fixture = true;
        }
    }
    Ok(fixture)
}

// Match the ARM64 kernel reports exactly. A partial mitigation can also
// start with "Mitigation:", including CSV2 without branch history protection.
fn reports(rows: impl Iterator<Item = io::Result<(String, String)>>) -> io::Result<()> {
    let required = ["meltdown", "spectre_v1", "spectre_v2", "spec_store_bypass"];
    let mut seen = [false; 4];
    for row in rows {
        let (name, value) = row?;
        let state = value.strip_suffix('\n').unwrap_or(&value);
        if !matches!(
            (name.as_str(), state),
            (_, "Not affected")
                | ("meltdown", "Mitigation: PTI")
                | ("spectre_v1", "Mitigation: __user pointer sanitization")
                | ("spectre_v2", "Mitigation: CSV2, BHB")
                | ("spectre_v2", "Mitigation: Branch predictor hardening")
                | ("spectre_v2", "Mitigation: Branch predictor hardening, BHB")
                | (
                    "spec_store_bypass",
                    "Mitigation: Speculative Store Bypass disabled via prctl"
                )
        ) {
            return Err(Error::other(format!("unsafe CPU state {name} {state}")));
        }
        if let Some(i) = required.iter().position(|key| *key == name) {
            if seen[i] {
                return Err(Error::other("duplicate CPU report"));
            }
            seen[i] = true;
        }
    }
    if !seen.iter().all(|present| *present) {
        return Err(Error::other("missing CPU report"));
    }
    Ok(())
}

// linux/prctl.h. libc does not export these for ARM64 musl.
const PR_GET_SPECULATION_CTRL: i32 = 52;
const PR_SET_SPECULATION_CTRL: i32 = 53;
const PR_SPEC_STORE_BYPASS: usize = 0;
const PR_SPEC_PRCTL: i32 = 1;
const PR_SPEC_DISABLE: i32 = 4;
const PR_SPEC_FORCE_DISABLE: i32 = 8;

fn lock_bypass(mut control: impl FnMut(i32, usize) -> io::Result<i32>) -> io::Result<()> {
    let current = control(PR_GET_SPECULATION_CTRL, 0)?;
    if current == 0 || current == PR_SPEC_DISABLE {
        return Ok(()); // Unaffected or globally mitigated.
    }
    if current & PR_SPEC_PRCTL != 0 {
        // Force-disable survives exec and prevents children from opting out.
        control(PR_SET_SPECULATION_CTRL, PR_SPEC_FORCE_DISABLE as usize)?;
        if control(PR_GET_SPECULATION_CTRL, 0)? == (PR_SPEC_PRCTL | PR_SPEC_FORCE_DISABLE) {
            return Ok(());
        }
    }
    Err(Error::other("store bypass protection unavailable"))
}

pub fn admit(args: &str) -> io::Result<()> {
    let fixture = trusted_fixture(args)?;
    let lock = lock_bypass(|op, value| {
        // SAFETY: all four variadic arguments are scalar unsigned longs.
        let status = unsafe { libc::prctl(op, PR_SPEC_STORE_BYPASS, value, 0usize, 0usize) };
        if status < 0 {
            return Err(Error::last_os_error());
        }
        Ok(status)
    });
    let result = fs::read_dir("/sys/devices/system/cpu/vulnerabilities")
        .and_then(|entries| {
            reports(entries.map(|entry| {
                let entry = entry?;
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| Error::other("invalid CPU report name"))?;
                Ok((name, fs::read_to_string(entry.path())?))
            }))
        })
        .and(lock);
    if fixture {
        eprintln!("BONSAI_TRUSTED_FIXTURE");
        if let Err(err) = result {
            eprintln!("CPU qualification failed: {err}");
        }
        return Ok(());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_requires_a_single_explicit_kernel_option() {
        assert!(!trusted_fixture("console=ttyAMA0").unwrap());
        assert!(trusted_fixture("ro bonsai.trusted_fixture=1 quiet").unwrap());
        for args in [
            "bonsai.trusted_fixture",
            "bonsai.trusted_fixture=0",
            "bonsai.trusted_fixture=1 bonsai.trusted_fixture=1",
            "-- bonsai.trusted_fixture=1",
            "label=\"text bonsai.trusted_fixture=1 more\"",
        ] {
            assert!(trusted_fixture(args).is_err());
        }
    }

    #[test]
    fn require_complete_arm_reports() {
        let valid = [
            ("spectre_v1", "Mitigation: __user pointer sanitization\n"),
            ("spectre_v2", "Mitigation: CSV2, BHB"),
            (
                "spec_store_bypass",
                "Mitigation: Speculative Store Bypass disabled via prctl",
            ),
            ("meltdown", "Not affected"),
        ];
        let check = |rows: &[(&str, &str)]| {
            reports(
                rows.iter()
                    .map(|(key, value)| Ok((key.to_string(), value.to_string()))),
            )
        };
        check(&valid).unwrap();
        assert!(check(&valid[..3]).is_err());
        for state in [
            "Mitigation: CSV2, but not BHB",
            "Mitigation: unknown",
            "Vulnerable",
            "Not affected\nVulnerable",
        ] {
            let mut bad = valid;
            bad[1].1 = state;
            assert!(check(&bad).is_err());
        }
        let mut extra = valid.to_vec();
        extra.push(("other", "Vulnerable"));
        assert!(check(&extra).is_err());
    }

    #[test]
    fn lock_requires_irreversible_readback() {
        for (readback, success) in [(9, true), (5, false), (3, false)] {
            let mut calls = [(52, 0, 3), (53, 8, 0), (52, 0, readback)].into_iter();
            let result = lock_bypass(|op, value| {
                let (expected, arg, status) = calls.next().unwrap();
                assert_eq!((op, value), (expected, arg));
                Ok(status)
            });
            assert_eq!(result.is_ok(), success);
            assert!(calls.next().is_none());
        }
        assert!(lock_bypass(|_, _| Ok(2)).is_err());
        lock_bypass(|_, _| Ok(0)).unwrap();
    }
}
