use memex_types::MemorySnapshotMb;

#[cfg(windows)]
pub fn read_process_memory_mb() -> MemorySnapshotMb {
    use core::mem::size_of;
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
            pmc.cb,
        )
    };
    if ok == 0 {
        return MemorySnapshotMb {
            private_mb: 0.0,
            working_set_mb: 0.0,
        };
    }
    const MIB: f64 = 1_048_576.0;
    MemorySnapshotMb {
        private_mb: pmc.PrivateUsage as f64 / MIB,
        working_set_mb: pmc.WorkingSetSize as f64 / MIB,
    }
}

#[cfg(not(windows))]
pub fn read_process_memory_mb() -> MemorySnapshotMb {
    MemorySnapshotMb {
        private_mb: 0.0,
        working_set_mb: 0.0,
    }
}

#[cfg(windows)]
pub fn compact_process_heaps() -> usize {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Memory::{GetProcessHeap, GetProcessHeaps, HeapCompact};

    let needed = unsafe { GetProcessHeaps(0, core::ptr::null_mut()) };
    if needed == 0 {
        unsafe {
            HeapCompact(GetProcessHeap(), 0);
        }
        return 1;
    }

    let mut heaps: Vec<HANDLE> = vec![core::ptr::null_mut(); needed as usize];
    let count = unsafe { GetProcessHeaps(needed, heaps.as_mut_ptr()) } as usize;
    let mut compacted = 0usize;
    for &heap in heaps.iter().take(count) {
        if !heap.is_null() {
            unsafe {
                HeapCompact(heap, 0);
            }
            compacted += 1;
        }
    }
    if compacted == 0 {
        unsafe {
            HeapCompact(GetProcessHeap(), 0);
        }
        return 1;
    }
    compacted
}

#[cfg(not(windows))]
pub fn compact_process_heaps() -> usize {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_memory_and_heap_compact_work() {
        let mem = read_process_memory_mb();
        assert!(
            mem.private_mb > 0.0,
            "expected positive private RAM, got {}",
            mem.private_mb
        );
        let heaps = compact_process_heaps();
        assert!(heaps >= 1, "expected at least one heap compacted");
    }
}
