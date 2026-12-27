//! The stack budget of recursion over user programs (BUG-0070).
//!
//! The compilers recurse over expressions, patterns and types, so a deeply
//! nested program could use up the stack, and a stack overflow aborts the
//! process. The compiling thread has a large stack (reserved lazily) and
//! declares it with [`set_budget`]; a pass that recurses over the program
//! asks [`exhausted`] before going deeper and reports a diagnostic instead.
//! The targets' stacks grow downwards (x86_64).

use std::cell::Cell;

thread_local! {
    /// The lowest stack address the guarded recursion may reach; 0 when
    /// the thread declared no budget.
    static LOWEST: Cell<usize> = const { Cell::new(0) };
}

/// Declares that the current thread has `size` bytes of stack below the
/// caller. The guarded recursion (the front ends) may use half of it: the
/// passes after them recurse over the same program without checking (a
/// long list literal nests in Core, not in the source), and are given
/// twice the room the front ends could use.
pub fn set_budget(size: usize) {
    let lowest = stack_pointer().saturating_sub(size / 2);
    LOWEST.with(|l| l.set(lowest.max(1)));
}

/// Whether the recursion over the program must stop going deeper: the
/// thread's budget is used up. Always false without a budget.
#[inline]
pub fn exhausted() -> bool {
    let lowest = LOWEST.with(|l| l.get());
    lowest != 0 && stack_pointer() < lowest
}

/// The bytes of the budget left below the caller for the guarded
/// recursion ([`exhausted`]): what a pass that recurses over the program
/// without asking can plan for (it has at least as much again below that,
/// [`set_budget`]). `None` when the thread declared no budget.
pub fn room() -> Option<usize> {
    let lowest = LOWEST.with(|l| l.get());
    (lowest != 0).then(|| stack_pointer().saturating_sub(lowest))
}

/// An address in the current stack frame.
#[inline(always)]
fn stack_pointer() -> usize {
    let marker = 0u8;
    std::hint::black_box(&marker) as *const u8 as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Recurses until the budget is used up; returns the depth reached.
    fn descend(n: u64) -> u64 {
        if exhausted() {
            return n;
        }
        // A frame of some size, kept by `black_box`.
        let pad = std::hint::black_box([n; 32]);
        descend(n + 1) + pad[0] - n
    }

    #[test]
    fn recursion_stops_within_the_budget() {
        const SIZE: usize = 4 << 20;
        let depth = std::thread::Builder::new()
            .stack_size(SIZE)
            .spawn(|| {
                set_budget(SIZE);
                descend(0)
            })
            .unwrap()
            .join()
            .unwrap();
        // Far more than any program needs is allowed, and the stack did
        // not overflow (which would abort the test binary).
        assert!(depth > 1000, "{depth}");
    }

    #[test]
    fn no_budget_never_stops() {
        let stopped = std::thread::spawn(exhausted).join().unwrap();
        assert!(!stopped);
        assert_eq!(std::thread::spawn(room).join().unwrap(), None);
    }

    #[test]
    fn room_is_what_is_left_of_the_budget() {
        const SIZE: usize = 4 << 20;
        let room = std::thread::Builder::new()
            .stack_size(SIZE)
            .spawn(|| {
                set_budget(SIZE);
                room()
            })
            .unwrap()
            .join()
            .unwrap()
            .unwrap();
        assert!(room > SIZE / 4 && room <= SIZE / 2, "{room}");
    }
}
