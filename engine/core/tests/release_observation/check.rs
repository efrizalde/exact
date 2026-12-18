extern crate std;

use super::*;
use core::mem::size_of;

#[test]
fn release_sampler_storage_is_absent() {
    // Measure the owners of the samplers in a 64-bit release test build.
    // Exclude the session's fault seeds. Layout still includes the test
    // counters and the material font metrics enabled by cfg(test).
    let sizes = [
        (
            "CoreSession",
            size_of::<CoreSession>() - size_of::<Seeds>(),
            1600,
        ),
        ("CompletionDoor", size_of::<CompletionDoor>(), 104),
        ("LayoutSeam", size_of::<layout_seam::LayoutSeam>(), 176),
        ("DemandGraph", size_of::<demand::DemandGraph>(), 48),
        ("Scene", size_of::<Scene>(), 224),
        ("KeyedCollection", size_of::<keyed::KeyedCollection>(), 144),
        ("KeyedIndex", size_of::<codec::KeyedIndex>(), 32),
        (
            "CountedOrderTree",
            size_of::<order_tree::CountedOrderTree>(),
            32,
        ),
    ];
    std::println!("{sizes:?}");
    for (name, actual, ceiling) in sizes {
        assert!(actual <= ceiling, "{name}: {actual} > {ceiling} bytes");
    }
    assert_eq!(size_of::<codec::BinaryCodec>(), 0);

    #[repr(C)]
    struct SessionWithRestoredSampler(CoreSession, CoreCounters);
    let (_, _, session_ceiling) = sizes[0];
    assert!(size_of::<SessionWithRestoredSampler>() - size_of::<Seeds>() > session_ceiling);
}
