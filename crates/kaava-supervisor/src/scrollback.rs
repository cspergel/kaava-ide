use std::collections::VecDeque;

/// Bounded byte history of a PTY's output, replayed to clients on attach.
pub struct Scrollback {
    buf: VecDeque<u8>,
    cap: usize,
}

impl Scrollback {
    pub fn new(cap: usize) -> Self {
        assert!(cap > 0, "scrollback capacity must be positive");
        Self { buf: VecDeque::with_capacity(cap.min(64 * 1024)), cap }
    }

    pub fn push(&mut self, data: &[u8]) {
        let data = &data[data.len().saturating_sub(self.cap)..];
        let overflow = (self.buf.len() + data.len()).saturating_sub(self.cap);
        self.buf.drain(..overflow);
        self.grow_for(self.buf.len() + data.len());
        self.buf.extend(data);
    }

    /// Grows geometrically (amortized O(1) pushes) but never past `cap`, so a full buffer holds
    /// exactly `cap` bytes of allocation instead of the next power of two.
    fn grow_for(&mut self, len: usize) {
        let have = self.buf.capacity();
        if len > have {
            let target = len.max(have.saturating_mul(2)).min(self.cap);
            self.buf.reserve_exact(target - self.buf.len());
        }
    }

    /// The most bytes it keeps.
    pub fn cap(&self) -> usize {
        self.cap
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Appends the history to `out`, so a caller can put it straight after a frame header without
    /// a second copy.
    pub fn append_to(&self, out: &mut Vec<u8>) {
        let (front, back) = self.buf.as_slices();
        out.reserve(front.len() + back.len());
        out.extend_from_slice(front);
        out.extend_from_slice(back);
    }

    /// Appends the history from its `skip`th byte on (none if `skip` is past the end).
    pub fn append_from(&self, skip: usize, out: &mut Vec<u8>) {
        let (front, back) = self.buf.as_slices();
        let (front, back) = if skip <= front.len() { (&front[skip..], back) } else { (&[][..], &back[(skip - front.len()).min(back.len())..]) };
        out.reserve(front.len() + back.len());
        out.extend_from_slice(front);
        out.extend_from_slice(back);
    }

    pub fn snapshot(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.append_to(&mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::Scrollback;

    #[test]
    fn keeps_everything_under_capacity() {
        let mut s = Scrollback::new(8);
        s.push(b"abc");
        s.push(b"de");
        assert_eq!(s.snapshot(), b"abcde");
    }

    #[test]
    fn exactly_at_capacity_drops_nothing() {
        let mut s = Scrollback::new(4);
        s.push(b"abcd");
        assert_eq!(s.snapshot(), b"abcd");
    }

    #[test]
    fn one_over_capacity_drops_exactly_the_oldest_byte() {
        let mut s = Scrollback::new(4);
        s.push(b"abcd");
        s.push(b"e");
        assert_eq!(s.snapshot(), b"bcde");
    }

    #[test]
    fn single_push_larger_than_capacity_keeps_its_tail() {
        let mut s = Scrollback::new(3);
        s.push(b"xy");
        s.push(b"123456");
        assert_eq!(s.snapshot(), b"456");
    }

    #[test]
    fn push_of_exactly_capacity_replaces_a_non_empty_buffer() {
        let mut s = Scrollback::new(4);
        s.push(b"xy");
        s.push(b"abcd");
        assert_eq!(s.snapshot(), b"abcd");
    }

    #[test]
    fn many_small_pushes_keep_the_tail_of_the_stream() {
        let mut s = Scrollback::new(7);
        let mut all = Vec::new();
        for i in 0..200u32 {
            let chunk: Vec<u8> = (0..(i % 5)).map(|j| b'a' + ((i + j) % 26) as u8).collect();
            s.push(&chunk);
            all.extend_from_slice(&chunk);
            let keep = all.len().min(7);
            assert_eq!(s.snapshot(), &all[all.len() - keep..], "after push {i}");
        }
    }

    #[test]
    fn memory_stays_bounded_by_capacity() {
        let cap = 100_000; // above the initial allocation, so the buffer has to grow
        let mut s = Scrollback::new(cap);
        for _ in 0..300 {
            s.push(&[b'x'; 1000]);
            assert!(s.buf.capacity() <= cap, "capacity {} exceeds cap {cap}", s.buf.capacity());
        }
        assert_eq!(s.snapshot().len(), cap);
    }

    #[test]
    #[should_panic(expected = "scrollback capacity must be positive")]
    fn zero_capacity_is_a_bug() {
        Scrollback::new(0);
    }

    /// Across the ring's two halves too: a buffer that has wrapped holds its bytes in two slices.
    #[test]
    fn append_from_returns_the_tail_from_any_point() {
        let mut s = Scrollback::new(8);
        s.push(b"abcdefgh");
        s.push(b"ijk"); // wrapped: "defghijk"
        for (skip, want) in [(0, &b"defghijk"[..]), (3, b"ghijk"), (5, b"ijk"), (6, b"jk"), (8, b""), (20, b"")] {
            let mut out = b"#".to_vec();
            s.append_from(skip, &mut out);
            assert_eq!(&out[1..], want, "from {skip}");
        }
    }
}
