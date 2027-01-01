use std::ffi::{c_uint, c_void};
use std::io::{Error, ErrorKind};

unsafe extern "C" {
    fn getrandom(buf: *mut c_void, len: usize, flags: c_uint) -> isize;
}

#[unsafe(no_mangle)]
extern "C" fn arc4random_buf(buf: *mut c_void, len: usize) {
    let mut filled = 0;
    while filled < len {
        // SAFETY: C's contract: `buf` has `len` writable bytes, and `filled` is less than `len`.
        let got = unsafe { getrandom(buf.byte_add(filled), len - filled, 0) };
        match usize::try_from(got) {
            Ok(got) => filled += got,
            Err(_) if Error::last_os_error().kind() == ErrorKind::Interrupted => {}
            Err(_) => std::process::abort(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUARD: u8 = 0xa5;

    fn filled(len: usize) -> Vec<u8> {
        let mut bytes = vec![0; len + 2];
        bytes[0] = GUARD;
        bytes[len + 1] = GUARD;
        arc4random_buf(bytes[1..].as_mut_ptr().cast(), len);
        assert_eq!((bytes[0], bytes[len + 1]), (GUARD, GUARD), "length {len}");
        bytes[1..=len].to_vec()
    }

    #[test]
    fn a_length_of_zero_changes_nothing() {
        let mut bytes = [GUARD; 3];
        arc4random_buf(bytes[1..].as_mut_ptr().cast(), 0);
        assert_eq!(bytes, [GUARD; 3]);
    }

    #[test]
    fn nothing_outside_the_buffer_is_written() {
        for len in [1, 256, 257, 100_000] {
            filled(len);
        }
    }

    #[test]
    fn a_long_buffer_is_filled_to_its_end_with_other_bytes_each_time() {
        let (first, second) = (filled(100_000), filled(100_000));
        assert_ne!(first, second);
        for bytes in [first, second] {
            assert_ne!(bytes[bytes.len() - 32..], [0; 32]);
        }
    }
}
