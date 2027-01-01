//! Linux backend: `sched_getaffinity` and `sched_setaffinity` on the calling
//! thread.

use core::ffi::c_ulong;
use core::hash::{Hash, Hasher};

use super::BindError;
use crate::topology::MAX_PROCESSOR_ID;

const WORD_BITS: usize = c_ulong::BITS as usize;
const WORDS: usize = MAX_PROCESSOR_ID / WORD_BITS;
const MASK_BYTES: usize = WORDS * (c_ulong::BITS as usize / 8);

// The kernel's `cpumask` layout is `unsigned long` words; 4 KiB covers the
// crate's 32 768-processor bound exactly.
const _: () =
    assert!(MASK_BYTES == 4096 && MAX_PROCESSOR_ID % WORD_BITS == 0 && WORDS <= u16::MAX as usize);

/// The processors one `sched_setaffinity` call can express: an inline bitmap
/// of `unsigned long` words, bit `n` of word `w` naming processor
/// `w * WORD_BITS + n`.
#[derive(Clone)]
pub(super) struct Mask {
    words: [c_ulong; WORDS],
    /// Canonical length of the active word prefix (`0..=WORDS`): every word at
    /// `index >= used_words` is guaranteed to be zero, so queries and
    /// iteration avoid scanning unused trailing words of the 4 KiB bitmap.
    used_words: u16,
}

impl PartialEq for Mask {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.active_words() == other.active_words()
    }
}

impl Eq for Mask {}

impl Hash for Mask {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.active_words().hash(state);
    }
}

/// Word index and bit of a processor, or `None` when the id is not a `usize`.
#[inline]
fn locate(processor: u32) -> Option<(usize, c_ulong)> {
    let bit = usize::try_from(processor).ok()?;
    Some((bit / WORD_BITS, 1 << (bit % WORD_BITS)))
}

#[inline]
fn words_len_u16(len: usize) -> u16 {
    u16::try_from(len).expect("invariant: Linux cpumask word count (<= 1024) fits in u16")
}

impl Mask {
    #[inline]
    fn active_words(&self) -> &[c_ulong] {
        &self.words[..usize::from(self.used_words)]
    }

    pub(super) fn from_processors(
        processors: impl Iterator<Item = u32>,
    ) -> Result<Self, BindError> {
        let mut words = [0; WORDS];
        let mut used_words = 0usize;
        for processor in processors {
            let (index, bit) = locate(processor).ok_or(BindError::OutOfRange { processor })?;
            *words
                .get_mut(index)
                .ok_or(BindError::OutOfRange { processor })? |= bit;
            used_words = used_words.max(index + 1);
        }
        Ok(Self {
            words,
            used_words: words_len_u16(used_words),
        })
    }

    #[inline]
    pub(super) fn contains(&self, processor: u32) -> bool {
        locate(processor).is_some_and(|(index, bit)| {
            self.active_words()
                .get(index)
                .is_some_and(|word| word & bit != 0)
        })
    }

    #[inline]
    pub(super) fn len(&self) -> u32 {
        self.active_words()
            .iter()
            .map(|word| word.count_ones())
            .sum()
    }

    pub(super) fn processors(&self) -> impl Iterator<Item = u32> + '_ {
        struct WordIter<'a> {
            words: &'a [c_ulong],
            word_index: usize,
            current: c_ulong,
        }
        impl Iterator for WordIter<'_> {
            type Item = u32;
            #[inline]
            fn next(&mut self) -> Option<u32> {
                while self.current == 0 {
                    self.current = *self.words.get(self.word_index)?;
                    self.word_index += 1;
                }
                let bit = self.current.trailing_zeros();
                self.current &= self.current - 1;
                let word_base = (self.word_index - 1) * WORD_BITS;
                u32::try_from(word_base).ok()?.checked_add(bit)
            }
        }
        WordIter {
            words: self.active_words(),
            word_index: 0,
            current: 0,
        }
    }
}

/// Reads the `errno` the failed call just left in the thread's error slot.
fn errno_error() -> BindError {
    // SAFETY: `__errno_location` has no preconditions and returns the calling
    // thread's valid, aligned `errno` slot, which this thread alone writes.
    let code = unsafe { *libc::__errno_location() };
    BindError::Os { code }
}

/// Reports the processors the calling thread may currently run on.
pub(super) fn current() -> Result<Mask, BindError> {
    let mut words = [0; WORDS];
    // SAFETY: pid 0 names the calling thread. `words` is a live, initialized
    // allocation of exactly `MASK_BYTES` bytes, the `cpusetsize` passed, which
    // is the length of the data pointed to, not `size_of::<cpu_set_t>()`; the
    // pointer cast keeps `unsigned long` alignment, and the kernel writes only
    // within the bytes.
    let status = unsafe { libc::sched_getaffinity(0, MASK_BYTES, words.as_mut_ptr().cast()) };
    if status == 0 {
        let used_words = words
            .iter()
            .rposition(|&word| word != 0)
            .map_or(0, |i| i + 1);
        Ok(Mask {
            words,
            used_words: words_len_u16(used_words),
        })
    } else {
        Err(errno_error())
    }
}

/// Confines the calling thread to `mask`; on `Err` its affinity is unchanged.
pub(super) fn apply(mask: &Mask) -> Result<(), BindError> {
    // SAFETY: pid 0 names the calling thread. `mask.words` is a live,
    // initialized allocation of exactly `MASK_BYTES` bytes, the `cpusetsize`
    // passed, the pointer cast keeps `unsigned long` alignment, and the kernel
    // retains nothing past the call.
    let status = unsafe { libc::sched_setaffinity(0, MASK_BYTES, mask.words.as_ptr().cast()) };
    if status == 0 {
        Ok(())
    } else {
        Err(errno_error())
    }
}
