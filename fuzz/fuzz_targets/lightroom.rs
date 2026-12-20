#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| numa_io::fuzzing::lightroom(data));
