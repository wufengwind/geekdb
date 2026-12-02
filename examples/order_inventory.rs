// Order/inventory sample, singular-name entry point.
//
// spec/v1/api.md §4 names the sample `examples/orders_inventory.rs`; the task
// brief asks for `examples/order_inventory.rs`. Instead of keeping two copies of
// the scenario (which would drift), this file includes the real one, so both
// commands run exactly the same code and the same assertions:
//
//   cargo run --example orders_inventory
//   cargo run --example order_inventory
//
// Keep this entry point as a thin alias of the specification-named example.
include!("orders_inventory.rs");
