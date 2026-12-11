//! External-consumer contract for the Tool Engine Runner Port.

use tool_engine::{DriveOutcome, Engine, EngineError, RunDriver};

struct ConsumerOwnedDriver;

impl RunDriver for ConsumerOwnedDriver {
    fn drive(&self, _engine: &Engine, _run_id: &str) -> Result<DriveOutcome, EngineError> {
        unreachable!("compile-time port test does not execute a ToolRun")
    }
}

#[test]
fn runner_port_is_public_object_safe_and_thread_safe() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<ConsumerOwnedDriver>();

    let _driver: Box<dyn RunDriver> = Box::new(ConsumerOwnedDriver);
}
