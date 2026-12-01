//! A pool can contain frames produced during a pause even if nobody polled it.
//! Never reuse that pool (or its stationary cache) after a control transition.
use super::*;

#[derive(Default)]
pub(super) struct Phase(AtomicU64);
impl Phase {
    pub(super) fn toggle(&self) -> bool {
        self.0.fetch_add(1, Ordering::AcqRel) & 1 != 0
    }
    pub(super) fn load(&self, order: Ordering) -> bool {
        self.0.load(order) & 1 != 0
    }
    pub(super) fn generation(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
}

pub(super) struct Source<S>(Option<(u64, S)>);
impl<S> Default for Source<S> {
    fn default() -> Self {
        Self(None)
    }
}
impl<S> Source<S> {
    pub(super) fn retire(&mut self, generation: u64) {
        if self.0.as_ref().is_some_and(|(g, _)| *g != generation) {
            self.0 = None;
        }
    }
    pub(super) fn poll<F>(
        &mut self,
        generation: u64,
        valid: impl Fn() -> bool,
        open: impl FnOnce() -> io::Result<S>,
        read: impl FnOnce(&mut S) -> io::Result<F>,
    ) -> io::Result<Option<F>> {
        self.retire(generation);
        if generation & 1 != 0 || !valid() {
            self.0 = None;
            return Ok(None);
        }
        if self.0.is_none() {
            self.0 = Some((generation, open()?));
        }
        if valid() {
            let frame = read(&mut self.0.as_mut().unwrap().1)?;
            if valid() {
                return Ok(Some(frame));
            }
        }
        self.0 = None;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pause_resume_during_read_retires_pool_and_requires_new_first_frame() {
        let phase = Phase::default();
        let mut source = Source::default();
        let first = source
            .poll(0, || phase.generation() == 0, || Ok(11), |v| Ok(*v))
            .unwrap();
        assert_eq!(first, Some(11));
        assert_eq!(
            source
                .poll(
                    0,
                    || phase.generation() == 0,
                    || panic!("duplicate pool"),
                    |v| {
                        phase.toggle();
                        phase.toggle();
                        Ok(*v)
                    }
                )
                .unwrap(),
            None
        );
        assert!(source.0.is_none());
        assert_eq!(
            source.poll(2, || true, || Ok(22), |v| Ok(*v)).unwrap(),
            Some(22)
        );
        phase.toggle();
        assert_eq!(
            source
                .poll(3, || true, || panic!("opened while paused"), |_| Ok(33))
                .unwrap(),
            None
        );
        assert!(source.0.is_none());
    }
}
