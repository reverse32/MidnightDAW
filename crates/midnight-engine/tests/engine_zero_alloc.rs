//! Integration proof verifying ZERO heap allocations during full multi-track
//! `RenderGraph::process_block` and `snapshot_telemetry` execution.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use midnight_engine::RenderGraph;
use midnight_model::{build_demo_project, DemoKind};

struct CountingAlloc;

thread_local! {
    static COUNTING_ENABLED: Cell<bool> = const { Cell::new(false) };
    static ALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
    static DEALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        COUNTING_ENABLED.with(|enabled| {
            if enabled.get() {
                ALLOC_COUNT.with(|c| c.set(c.get() + 1));
            }
        });
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        COUNTING_ENABLED.with(|enabled| {
            if enabled.get() {
                DEALLOC_COUNT.with(|c| c.set(c.get() + 1));
            }
        });
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

#[test]
fn full_multitrack_render_graph_performs_zero_audio_thread_allocations() {
    let sr = 48_000.0;
    let block = 512;

    let proj = build_demo_project(DemoKind::MidnightSkyline);
    let mut graph = RenderGraph::new(sr);
    graph.load_project(proj, Vec::new());
    graph.set_playing(true);

    let mut left = vec![0.0_f32; block];
    let mut right = vec![0.0_f32; block];

    // Warm up TLS before enabling allocation counting.
    COUNTING_ENABLED.with(|e| e.set(false));
    ALLOC_COUNT.with(|c| c.set(0));
    DEALLOC_COUNT.with(|c| c.set(0));

    COUNTING_ENABLED.with(|e| e.set(true));

    let mut last_peak = -96.0_f32;
    for b in 0..500 {
        graph.process_block(&mut left, &mut right);
        if b % 2 == 0 {
            let tel = graph.snapshot_telemetry(1.5, 0, block, "Null (Headless)");
            last_peak = last_peak.max(tel.master_meter.peak_l_db);
        }
    }

    COUNTING_ENABLED.with(|e| e.set(false));

    let allocs = ALLOC_COUNT.with(|c| c.get());
    let deallocs = DEALLOC_COUNT.with(|c| c.get());

    assert_eq!(
        allocs, 0,
        "RenderGraph audio thread allocated {allocs} times!"
    );
    assert_eq!(
        deallocs, 0,
        "RenderGraph audio thread deallocated {deallocs} times!"
    );
    assert!(
        last_peak > -40.0,
        "expected audible demo output, got {last_peak}"
    );
}
