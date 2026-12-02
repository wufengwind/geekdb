// The frozen acceptance map names this target `v1_buffer_pool`, while the task
// brief names `v1_buffer`. Keep one canonical test suite and expose it under both
// names so either dispatched command exercises the same assertions.
include!("v1_buffer.rs");