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
        if data.len() >= self.cap {
            self.buf.clear();
            self.buf.extend(&data[data.len() - self.cap..]);
            return;
        }
        let overflow = (self.buf.len() + data.len()).saturating_sub(self.cap);
        self.buf.drain(..overflow);
        self.buf.extend(data);
    }

    pub fn snapshot(&self) -> Vec<u8> {
        self.buf.iter().copied().collect()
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
    #[should_panic]
    fn zero_capacity_is_a_bug() {
        Scrollback::new(0);
    }
}
