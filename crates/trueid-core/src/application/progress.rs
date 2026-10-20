/// Sink for capture-stage updates. Driving adapters may stream these over IPC.
pub trait Progress: Send + Sync {
    fn report(&self, stage: &'static str, frame: Option<u32>);
}

/// Discard progress (tests, callers that only want the final result).
pub struct NoopProgress;

impl Progress for NoopProgress {
    fn report(&self, _stage: &'static str, _frame: Option<u32>) {}
}
