use t3_frame_parts::{PART_PREFIX, PART_RECEIVED_FRAME};

#[derive(Default)]
pub struct FrameJoiner {
    pending: String,
}

impl FrameJoiner {
    pub fn join(&mut self, frame: &str) -> String {
        if let Some(part) = frame.strip_prefix(PART_PREFIX) {
            self.pending.push_str(part);
            return PART_RECEIVED_FRAME.to_owned();
        }
        if self.pending.is_empty() {
            return frame.to_owned();
        }
        let mut whole = std::mem::take(&mut self.pending);
        whole.push_str(frame);
        whole
    }
}
