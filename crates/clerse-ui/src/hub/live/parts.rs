use super::*;

pub(super) fn s(x: &str) -> String {
    x.to_string()
}

pub(super) fn btn(key: &str, label: &str, style: BtnStyle) -> Btn {
    Btn {
        key: s(key),
        label: s(label),
        tip: None,
        style,
    }
}

pub(super) fn hint(keys: &str, label: &str) -> Hint {
    Hint {
        keys: s(keys),
        label: s(label),
    }
}

pub(super) fn head(label: &str, count: usize) -> Head {
    Head {
        label: s(label),
        count: Some(count as u32),
        unit: None,
    }
}

pub(super) fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

pub(super) fn secs_left(r: &PermissionRequest, now: i64) -> Option<u64> {
    r.deadline_ms.map(|at| secs_until(at, now))
}

pub(super) fn secs_until(deadline_ms: i64, now: i64) -> u64 {
    ((deadline_ms - now).max(0) as u64).div_ceil(1000)
}
