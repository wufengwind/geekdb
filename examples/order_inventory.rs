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
// The include must be the first item in the file: the included module documents
// itself with `//!` inner doc comments, which rustc only accepts before items.
include!("orders_inventory.rs");
