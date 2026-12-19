//! Lock-free Single-Producer Single-Consumer (SPSC) ring buffer for UI <-> Audio thread communication.

use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct SpscInner<T> {
    capacity: usize,
    buffer: Vec<UnsafeCell<MaybeUninit<T>>>,
    head: AtomicUsize, // Read index (written only by consumer)
    tail: AtomicUsize, // Write index (written only by producer)
}

unsafe impl<T: Send> Send for SpscInner<T> {}
unsafe impl<T: Send> Sync for SpscInner<T> {}

impl<T> Drop for SpscInner<T> {
    fn drop(&mut self) {
        let mut head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Relaxed);
        while head != tail {
            unsafe {
                (*self.buffer[head].get()).assume_init_drop();
            }
            head = (head + 1) % self.capacity;
        }
    }
}

pub struct SpscProducer<T> {
    inner: Arc<SpscInner<T>>,
}

pub struct SpscConsumer<T> {
    inner: Arc<SpscInner<T>>,
}

/// Create a bounded lock-free SPSC ring buffer holding up to `capacity` items.
pub fn spsc_channel<T: Send>(capacity: usize) -> (SpscProducer<T>, SpscConsumer<T>) {
    let ring_cap = capacity.max(2) + 1;
    let mut buffer = Vec::with_capacity(ring_cap);
    for _ in 0..ring_cap {
        buffer.push(UnsafeCell::new(MaybeUninit::uninit()));
    }
    let inner = Arc::new(SpscInner {
        capacity: ring_cap,
        buffer,
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
    });
    (
        SpscProducer {
            inner: Arc::clone(&inner),
        },
        SpscConsumer { inner },
    )
}

impl<T: Send> SpscProducer<T> {
    /// Push `value` without blocking or allocating. Returns `Err(value)` if the ring is full.
    pub fn try_push(&self, value: T) -> Result<(), T> {
        let tail = self.inner.tail.load(Ordering::Relaxed);
        let next_tail = (tail + 1) % self.inner.capacity;
        let head = self.inner.head.load(Ordering::Acquire);
        if next_tail == head {
            return Err(value);
        }
        unsafe {
            (*self.inner.buffer[tail].get()).write(value);
        }
        self.inner.tail.store(next_tail, Ordering::Release);
        Ok(())
    }
}

impl<T: Send> SpscConsumer<T> {
    /// Pop the next item without blocking or allocating. Returns `None` if empty.
    pub fn try_pop(&self) -> Option<T> {
        let head = self.inner.head.load(Ordering::Relaxed);
        let tail = self.inner.tail.load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        let value = unsafe { (*self.inner.buffer[head].get()).assume_init_read() };
        let next_head = (head + 1) % self.inner.capacity;
        self.inner.head.store(next_head, Ordering::Release);
        Some(value)
    }

    /// Pop all available items and return the most recent one (useful for telemetry streams).
    pub fn pop_latest(&self) -> Option<T> {
        let mut latest = None;
        while let Some(item) = self.try_pop() {
            latest = Some(item);
        }
        latest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spsc_concurrent_transfer_preserves_order() {
        let (tx, rx) = spsc_channel::<u64>(64);
        let count = 10_000_u64;

        let producer = std::thread::spawn(move || {
            for i in 0..count {
                while tx.try_push(i).is_err() {
                    std::thread::yield_now();
                }
            }
        });

        let mut received = 0_u64;
        while received < count {
            if let Some(v) = rx.try_pop() {
                assert_eq!(v, received);
                received += 1;
            } else {
                std::thread::yield_now();
            }
        }
        producer.join().unwrap();
    }
}
