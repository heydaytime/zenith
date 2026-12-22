use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;

use wasm_bindgen_futures::spawn_local;

type Job = Pin<Box<dyn Future<Output = ()>>>;

#[derive(Default)]
struct Queue {
    running: usize,
    waiting: VecDeque<Job>,
}

impl Queue {
    fn next(&mut self) -> Option<Job> {
        if self.running >= limit() {
            return None;
        }
        let job = self.waiting.pop_front()?;
        self.running += 1;
        Some(job)
    }
}

thread_local! {
    static QUEUE: RefCell<Queue> = RefCell::default();
}

fn limit() -> usize {
    let threads = web_sys::window().map_or(1.0, |window| window.navigator().hardware_concurrency());
    (threads / 2.0).max(1.0) as usize
}

pub(super) fn push(job: impl Future<Output = ()> + 'static) {
    QUEUE.with_borrow_mut(|queue| queue.waiting.push_back(Box::pin(job)));
    pump();
}

fn pump() {
    while let Some(job) = QUEUE.with_borrow_mut(Queue::next) {
        spawn_local(async move {
            job.await;
            QUEUE.with_borrow_mut(|queue| queue.running -= 1);
            pump();
        });
    }
}
