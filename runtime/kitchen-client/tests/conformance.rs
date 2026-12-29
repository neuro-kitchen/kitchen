//! The rules of the runtime API, in process: `cargo test -p kitchen-client --features conformance`.

use kitchen_client::conformance::in_process;

kitchen_client::conformance_tests!(in_process);
