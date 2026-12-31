//! Messages to send in the background, one at a time: emails and phone notifications.
//!
//! One that fails is tried 3 more times over 15 minutes, and the others don't wait for it. Those
//! still to be sent are only kept in memory, so a restart loses them.
//!
//! ```ignore
//! let (queue, mut work) = Queue::new(clock);
//! queue.run_by(tokio::spawn(async move {
//!     while let Some(waiting) = work.next().await {
//!         if send(&waiting.item).await.is_err()
//!             && let Err(tries) = work.again(waiting)
//!         {
//!             eprintln!("given up after {tries} tries");
//!         }
//!     }
//! }));
//! queue.add(items);
//! ```

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::Notify;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::clock::Clock;

/// The wait before each further try.
const WAITS: [Duration; 3] = [
    Duration::from_secs(60),
    Duration::from_secs(4 * 60),
    Duration::from_secs(10 * 60),
];
/// How long the program waits for what is just being sent when it stops.
const PATIENCE_AT_THE_END: Duration = Duration::from_secs(5);

pub struct Queue<T> {
    list: UnboundedSender<T>,
    worker: Mutex<Option<JoinHandle<()>>>,
    stopping: Arc<Notify>,
}

/// The queue's other end, for the task that does the sending.
pub struct Work<T> {
    new: UnboundedReceiver<T>,
    list: Vec<Waiting<T>>,
    clock: Arc<dyn Clock>,
    stopping: Arc<Notify>,
}

/// Something to send, once it is time.
pub struct Waiting<T> {
    pub item: T,
    failures: usize,
    due: Duration,
}

impl<T> Waiting<T> {
    /// How often it has been tried, this time included.
    pub fn tries(&self) -> usize {
        self.failures + 1
    }
}

impl<T> Queue<T> {
    pub fn new(clock: Arc<dyn Clock>) -> (Self, Work<T>) {
        let (list, new) = unbounded_channel();
        let stopping = Arc::new(Notify::new());
        let queue = Self {
            list,
            worker: Mutex::default(),
            stopping: stopping.clone(),
        };
        let work = Work {
            new,
            list: Vec::new(),
            clock,
            stopping,
        };
        (queue, work)
    }

    /// Say which task does the sending, so that `stop` can wait for it.
    pub fn run_by(&self, worker: JoinHandle<()>) {
        *self.worker.lock().unwrap_or_else(PoisonError::into_inner) = Some(worker);
    }

    pub fn add(&self, items: impl IntoIterator<Item = T>) {
        for item in items {
            // An error means that the program is stopping.
            let _ = self.list.send(item);
        }
    }

    /// Stop. What waits is lost, but one that is just being sent is finished.
    pub async fn stop(&self) {
        let worker = self
            .worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        self.stopping.notify_one();
        if let Some(mut worker) = worker
            && timeout(PATIENCE_AT_THE_END, &mut worker).await.is_err()
        {
            worker.abort();
        }
    }
}

impl<T> Work<T> {
    /// Wait for the next one that is due. None: the program is stopping.
    pub async fn next(&mut self) -> Option<Waiting<T>> {
        loop {
            // Of those due at the same time, the first in the list.
            let next = (0..self.list.len()).min_by_key(|at| self.list[*at].due);
            let due = next.map_or(Duration::MAX, |at| self.list[at].due);
            tokio::select! {
                biased;
                () = self.stopping.notified() => return None,
                Some(item) = self.new.recv() => {
                    let (failures, due) = (0, self.clock.running());
                    self.list.push(Waiting { item, failures, due });
                }
                () = self.clock.wait_until(due) => {
                    let Some(at) = next else { continue };
                    return Some(self.list.remove(at));
                }
            }
        }
    }

    /// Try one that failed again, after a wait. If it had its last try, it is an error with the
    /// number of tries.
    pub fn again(&mut self, mut waiting: Waiting<T>) -> Result<(), usize> {
        let wait = WAITS.get(waiting.failures).ok_or(waiting.tries())?;
        waiting.failures += 1;
        waiting.due = self.clock.running() + *wait;
        self.list.push(waiting);
        Ok(())
    }
}
