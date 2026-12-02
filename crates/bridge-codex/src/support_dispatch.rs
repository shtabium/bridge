//! Bounded support work independent of the renderer's CDP event pump.
use serde_json::Value;
use std::sync::mpsc::{self, Receiver, Sender};

pub(crate) struct Completion {
    pub request_id: String,
    pub result: Result<Value, String>,
    general: bool,
}
pub(crate) struct SupportDispatch {
    sender: Sender<Completion>,
    receiver: Receiver<Completion>,
    in_flight: usize,
    general_in_flight: usize,
}
impl Default for SupportDispatch {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            sender,
            receiver,
            in_flight: 0,
            general_in_flight: 0,
        }
    }
}
impl SupportDispatch {
    pub fn submit(
        &mut self,
        request_id: String,
        metadata: bool,
        work: impl FnOnce() -> Result<Value, String> + Send + 'static,
    ) -> Result<(), String> {
        // Two slots remain available to history, notification and read-state work.
        if self.in_flight >= 8 || (!metadata && self.general_in_flight >= 6) {
            return Err("Support is busy; retry this request with its original identity".into());
        }
        let sender = self.sender.clone();
        std::thread::Builder::new()
            .name("bridge-support".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                    .unwrap_or_else(|_| {
                        Err("Support result is unknown; recover the original request".into())
                    });
                let _ = sender.send(Completion {
                    request_id,
                    result,
                    general: !metadata,
                });
            })
            .map_err(|_| "Support worker unavailable".to_string())?;
        self.in_flight += 1;
        if !metadata {
            self.general_in_flight += 1;
        }
        Ok(())
    }
    pub fn has_pending(&self) -> bool {
        self.in_flight != 0
    }
    pub fn next_completed(&mut self) -> Option<Completion> {
        let completed = self.receiver.try_recv().ok()?;
        self.in_flight -= 1;
        if completed.general {
            self.general_in_flight -= 1;
        }
        Some(completed)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };
    #[test]
    fn a_stalled_support_request_does_not_block_other_replies_and_workers_are_bounded() {
        let mut dispatch = SupportDispatch::default();
        let mut releases = vec![];
        for n in 0..6 {
            let (tx, rx) = mpsc::channel();
            releases.push(tx);
            dispatch
                .submit(format!("slow-{n}"), false, move || {
                    rx.recv().unwrap();
                    Ok(Value::Null)
                })
                .unwrap();
        }
        dispatch
            .submit("fast".into(), true, || Ok(Value::Bool(true)))
            .unwrap();
        assert!(
            dispatch
                .submit("overflow-transfer".into(), false, || Ok(Value::Null))
                .is_err()
        );
        let (second_tx, second_rx) = mpsc::channel();
        dispatch
            .submit("second-metadata".into(), true, move || {
                second_rx.recv().unwrap();
                Ok(Value::Null)
            })
            .unwrap();
        assert!(
            dispatch
                .submit("overflow-metadata".into(), true, || Ok(Value::Null))
                .is_err()
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        let completed = loop {
            if let Some(result) = dispatch.next_completed() {
                break result;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(completed.request_id, "fast");
        assert_eq!(completed.result.unwrap(), Value::Bool(true));
        second_tx.send(()).unwrap();
        for release in releases {
            release.send(()).unwrap();
        }
    }
}
