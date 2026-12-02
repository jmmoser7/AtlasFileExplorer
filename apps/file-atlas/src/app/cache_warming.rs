//! View-independent, lossless admission of a post-scan thumbnail warm plan.
use atlas_core::thumbs::{ThumbRequest, WarmAdmission};
use std::collections::{HashSet, VecDeque};

const OUTSTANDING: usize = 64;
const ADMISSIONS_PER_FRAME: usize = 64;

#[derive(Default)]
pub(super) struct WarmBacklog {
    generation: u64,
    waiting: VecDeque<ThumbRequest>,
    admitted: HashSet<u32>,
}
impl WarmBacklog {
    pub(super) fn clear(&mut self) {
        self.waiting.clear();
        self.admitted.clear();
    }
    pub(super) fn replace(&mut self, generation: u64, requests: Vec<ThumbRequest>) {
        self.generation = generation;
        self.waiting = requests.into();
        self.admitted.clear();
    }
    pub(super) fn remaining(&self) -> usize {
        self.waiting.len() + self.admitted.len()
    }
    pub(super) fn complete(&mut self, generation: u64, id: u32) {
        if generation == self.generation {
            self.admitted.remove(&id);
        }
    }
    pub(super) fn refill(
        &mut self,
        mut admit: impl FnMut(ThumbRequest) -> Result<WarmAdmission, ThumbRequest>,
    ) {
        for _ in 0..ADMISSIONS_PER_FRAME {
            if self.admitted.len() >= OUTSTANDING {
                break;
            }
            let Some(request) = self.waiting.pop_front() else {
                break;
            };
            if request.generation != self.generation {
                continue;
            }
            let id = request.id;
            match admit(request) {
                Ok(WarmAdmission::Queued) => {
                    self.admitted.insert(id);
                }
                Ok(WarmAdmission::AlreadyQueued | WarmAdmission::Stale) => {}
                Err(request) => {
                    self.waiting.push_front(request);
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    fn request(id: u32) -> ThumbRequest {
        ThumbRequest {
            id,
            generation: 7,
            path: PathBuf::from("offscreen.png"),
            key: format!("{id}"),
            color_only: false,
            shared_dir: None,
            src_bytes: 0,
            pdf_page: None,
        }
    }
    #[test]
    fn a_stationary_view_eventually_warms_more_than_the_pool_cap_without_losing_a_file() {
        let total = atlas_core::thumbs::WARM_QUEUE_CAP + 97;
        let mut backlog = WarmBacklog::default();
        backlog.replace(7, (0..total as u32).map(request).collect());
        let mut seen = HashSet::new();
        let mut completed = 0;
        while backlog.remaining() > 0 {
            let mut frame = Vec::new();
            backlog.refill(|request| {
                assert!(
                    seen.insert(request.id),
                    "an offscreen file was admitted twice"
                );
                frame.push(request.id);
                Ok(WarmAdmission::Queued)
            });
            assert!(frame.len() <= ADMISSIONS_PER_FRAME);
            assert!(backlog.admitted.len() <= OUTSTANDING);
            for id in frame {
                backlog.complete(7, id);
                completed += 1;
            }
            assert_eq!(backlog.remaining(), total - completed);
        }
        assert_eq!(seen.len(), total);
    }
    #[test]
    fn full_retains_the_request_and_duplicates_and_stale_results_do_not_strand_progress() {
        let mut backlog = WarmBacklog::default();
        backlog.replace(7, vec![request(1), request(2), request(3)]);
        backlog.refill(Err);
        assert_eq!(backlog.remaining(), 3);
        backlog.refill(|request| {
            Ok(if request.id == 1 {
                WarmAdmission::AlreadyQueued
            } else if request.id == 2 {
                WarmAdmission::Stale
            } else {
                WarmAdmission::Queued
            })
        });
        assert_eq!(backlog.remaining(), 1);
        backlog.complete(6, 3);
        assert_eq!(backlog.remaining(), 1);
        backlog.complete(7, 3);
        assert_eq!(backlog.remaining(), 0);
    }
}
